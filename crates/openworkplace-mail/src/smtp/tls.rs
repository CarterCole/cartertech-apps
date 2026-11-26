//! The certificate of STARTTLS: PEM files, read at start and again on [`TlsCertificate::reload`],
//! and a rustls server that speaks TLS 1.2 and 1.3 only.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use sha2::{Digest, Sha256};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::crypto::{CryptoProvider, ring};
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::rustls::{self, ProtocolVersion, ServerConfig, ServerConnection};
use zeroize::Zeroizing;

/// The most octets of either file.
const MAX_FILE: u64 = 1 << 20;

/// What a session negotiated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsInfo {
    /// `TLSv1.2` or `TLSv1.3`.
    pub version: &'static str,
    /// The IANA name of the cipher suite (RFC 8314 section 4.3).
    pub cipher: String,
}

impl TlsInfo {
    pub(super) fn of(connection: &ServerConnection) -> io::Result<Self> {
        let version = match connection.protocol_version() {
            Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
            Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
            _ => return Err(io::Error::other("no supported TLS version was negotiated")),
        };
        let suite = connection
            .negotiated_cipher_suite()
            .and_then(|s| s.suite().as_str())
            .ok_or_else(|| io::Error::other("no cipher suite was negotiated"))?;
        // rustls marks the TLS 1.3 suites in a way the IANA registry does not.
        let cipher = match suite.strip_prefix("TLS13_") {
            Some(rest) => format!("TLS_{rest}"),
            None => suite.to_owned(),
        };
        Ok(TlsInfo { version, cipher })
    }
}

/// Why the certificate files cannot be used. Nothing quotes them.
#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    /// The certificate file cannot be read or holds no certificate.
    #[error("the certificate file {0}")]
    Certificate(String),
    /// The key file cannot be read or holds no private key.
    #[error("the private key file {0}")]
    Key(String),
    /// The key is not the one the certificate names.
    #[error("the private key does not belong to the certificate")]
    Mismatch,
    /// rustls cannot use the pair.
    #[error("the certificate or its key is not usable: {0}")]
    Unusable(rustls::Error),
}

/// The certificate in use, which the handshake asks for.
#[derive(Debug)]
struct Current(RwLock<Arc<CertifiedKey>>);

impl ResolvesServerCert for Current {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        // One certificate, whatever name is asked for.
        Some(
            self.0
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    }
}

/// A certificate chain and its key, from two PEM files or from memory.
pub struct TlsCertificate {
    /// Where the certificate and key were read, if from files.
    source: Option<(PathBuf, PathBuf)>,
    current: Arc<Current>,
    server: Arc<ServerConfig>,
    /// The digest of the files in use.
    loaded: Mutex<[u8; 32]>,
}

impl fmt::Debug for TlsCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsCertificate")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    use std::io::Read as _;
    let failed = |e: io::Error| format!("cannot be read: {}", e.kind());
    let file = std::fs::File::open(path).map_err(failed)?;
    // Sized once, so reading leaves no copy of a key behind.
    let size = file.metadata().map_err(failed)?.len();
    if size > MAX_FILE {
        return Err("is too large".to_owned());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_FILE.min(size + 1) as usize));
    file.take(MAX_FILE)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok(bytes)
}

/// The two files, and a digest that changes when either does.
struct Files {
    certificate: Zeroizing<Vec<u8>>,
    key: Zeroizing<Vec<u8>>,
    digest: [u8; 32],
}

impl Files {
    fn read(certificate: &Path, key: &Path) -> Result<Self, TlsError> {
        let certificate = read(certificate).map_err(TlsError::Certificate)?;
        let key = read(key).map_err(TlsError::Key)?;
        Ok(Files::new(certificate, key))
    }

    fn new(certificate: Zeroizing<Vec<u8>>, key: Zeroizing<Vec<u8>>) -> Self {
        let mut digest = Sha256::new();
        digest.update(Sha256::digest(&certificate));
        digest.update(Sha256::digest(&key));
        Files {
            certificate,
            key,
            digest: digest.finalize().into(),
        }
    }

    fn parse(&self, provider: &CryptoProvider) -> Result<CertifiedKey, TlsError> {
        let none = || TlsError::Certificate("holds no usable PEM certificate".to_owned());
        let chain = CertificateDer::pem_slice_iter(&self.certificate)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| none())?;
        if chain.is_empty() {
            return Err(none());
        }
        let key = PrivateKeyDer::from_pem_slice(&self.key)
            .map_err(|_| TlsError::Key("holds no usable PEM private key".to_owned()))?;
        CertifiedKey::from_der(chain, key, provider).map_err(|e| match e {
            rustls::Error::InconsistentKeys(_) => TlsError::Mismatch,
            e => TlsError::Unusable(e),
        })
    }
}

impl TlsCertificate {
    /// Read the certificate chain (the server's own first) and its private key.
    pub fn load(certificate: &Path, key: &Path) -> Result<Arc<Self>, TlsError> {
        let files = Files::read(certificate, key)?;
        Self::build(files, Some((certificate.to_owned(), key.to_owned())))
    }

    /// A certificate chain and key already in memory, in PEM. There is nothing to reload.
    pub fn from_pem(certificate: &[u8], key: &[u8]) -> Result<Arc<Self>, TlsError> {
        let files = Files::new(
            Zeroizing::new(certificate.to_vec()),
            Zeroizing::new(key.to_vec()),
        );
        Self::build(files, None)
    }

    fn build(files: Files, source: Option<(PathBuf, PathBuf)>) -> Result<Arc<Self>, TlsError> {
        let provider = Arc::new(ring::default_provider());
        let current = Arc::new(Current(RwLock::new(Arc::new(files.parse(&provider)?))));
        let server = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .map_err(TlsError::Unusable)?
            .with_no_client_auth()
            .with_cert_resolver(current.clone());
        Ok(Arc::new(TlsCertificate {
            source,
            current,
            server: Arc::new(server),
            loaded: Mutex::new(files.digest),
        }))
    }

    /// Read the files again. True if they changed and new handshakes use them; on an
    /// error the certificate in use stays.
    pub fn reload(&self) -> Result<bool, TlsError> {
        let Some((certificate, key)) = &self.source else {
            return Ok(false);
        };
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let files = Files::read(certificate, key)?;
        if files.digest == *loaded {
            return Ok(false);
        }
        let next = Arc::new(files.parse(self.server.crypto_provider())?);
        *self
            .current
            .0
            .write()
            .unwrap_or_else(PoisonError::into_inner) = next;
        *loaded = files.digest;
        Ok(true)
    }

    pub(super) fn acceptor(&self) -> TlsAcceptor {
        TlsAcceptor::from(self.server.clone())
    }
}
