//! The openworkplace server and admin command.
//!
//! Settings come from the environment as `OPENWORKPLACE_*` (see [`config`]); command
//! line arguments only say what to do.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

mod admin;
mod config;
mod custody;
mod device;
mod dns;
mod error;
mod healthcheck;
mod hub;
mod identity;
mod mail;
mod outbound;
mod serve;
mod terminal;
mod trial;
mod web;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use openworkplace_types::{AccountId, EmailAddress, EmailId, TenantId};

use crate::config::Env;
use crate::error::Error;

/// Settings help shown under `--help`.
const SETTINGS: &str = "\
Settings come from the environment:
  OPENWORKPLACE_DATABASE_URL_FILE   file holding the Postgres URL of the restricted
                                    runtime role (OPENWORKPLACE_DATABASE_URL is accepted
                                    only for a URL without a password)
  OPENWORKPLACE_DATABASE_OWNER_URL_FILE
                                    file holding the Postgres URL of the schema's owner,
                                    directly to the database (migrate only)
  OPENWORKPLACE_DATABASE_RUNTIME_ROLE
                                    the role migrate grants to (the one the runtime URL
                                    connects as)
  OPENWORKPLACE_BLOB_DIR            directory of sealed raw messages (serve, mail)
  OPENWORKPLACE_KEY_STATE_DIR       how far key logs, records and shared keys were seen,
                                    so a database put back is noticed (key-state in the
                                    blob directory; never restore it with the database)
  OPENWORKPLACE_BINDING_KEY_FILE    secret binding accounts to identities and addresses to
                                    accounts (serve, address, identity, device add)
  OPENWORKPLACE_KITH_HUB_URL        Kith hub to fetch key logs from (none: file imports only)
  OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS
                                    with a hub, defer mail if its log was not fetched within
                                    this many seconds (120)
  OPENWORKPLACE_HOSTNAME            this server's mail host name (localhost)
  OPENWORKPLACE_SMTP_LISTEN         SMTP address (127.0.0.1:2525)
  OPENWORKPLACE_TLS_CERT_FILE       PEM certificate chain for SMTP STARTTLS, and
  OPENWORKPLACE_TLS_KEY_FILE        its PEM private key (none: no STARTTLS); both are read
                                    again on SIGHUP and when they change
  OPENWORKPLACE_TLS_SELF_SIGNED     true makes a throwaway certificate at start (trials)
  OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC
                                    true to bind SMTP beyond loopback without a certificate
  OPENWORKPLACE_SMTP_AUTH           dns (SPF, DKIM, DMARC; the default) or none
  OPENWORKPLACE_APP_LISTEN          web app, API and health endpoints (127.0.0.1:8080)
  OPENWORKPLACE_PUBLIC_URL          the origin browsers use (http://localhost:8080)
  OPENWORKPLACE_APP_ALLOW_INSECURE_PUBLIC
                                    true to bind the app beyond loopback with an http URL
  OPENWORKPLACE_WEB_DIR             built files of the web client (none)
  OPENWORKPLACE_HUB_DATA_DIR        data of the embedded Kith hub, which turns on sign-in
                                    and the mail API (builds with feature embedded-hub)
  OPENWORKPLACE_TRIAL               true: a first sign-in makes an account and address
  OPENWORKPLACE_SIGNUP              open or invite: who may sign up on the embedded hub
                                    (open in trial mode, otherwise invite)
  OPENWORKPLACE_APP_BEHIND_PROXY    true behind one reverse proxy, which names the client
                                    last in X-Forwarded-For
  OPENWORKPLACE_APP_LIMITS          changes to the web limits, as 'signin=60/600,
                                    connections=512' (docs/design.md)
  OPENWORKPLACE_TRIAL_DOMAIN        the domain of those addresses (openworkplace.test)
  OPENWORKPLACE_HTTP_LISTEN         a further loopback listener for health alone (none)
  OPENWORKPLACE_SWEEP_INTERVAL_SECS how often abandoned blobs are removed (3600)
  OPENWORKPLACE_OUTBOUND_KEY_FILE   secret that encrypts queued mail and DKIM keys; with
                                    it, serve sends mail (serve, dkim generate)
  OPENWORKPLACE_MAIL_MODE           sandbox (the default: nothing leaves the machine),
                                    relay or direct
  OPENWORKPLACE_RELAY_HOST          the smart host of relay mode
  OPENWORKPLACE_RELAY_PORT          its port (587, or 465 with implicit TLS)
  OPENWORKPLACE_RELAY_TLS           starttls (the default) or implicit; always required
  OPENWORKPLACE_RELAY_CA_FILE       PEM authorities trusted for it besides the public ones
  OPENWORKPLACE_RELAY_USERNAME_FILE and OPENWORKPLACE_RELAY_PASSWORD_FILE
                                    its AUTH PLAIN account (both or neither)
  OPENWORKPLACE_OUTBOUND_REQUIRE_TLS
                                    true: direct mode never sends in cleartext
  OPENWORKPLACE_OUTBOUND_MAX_SIZE   the largest message in octets (37748736)
  OPENWORKPLACE_OUTBOUND_RECIPIENTS_PER_HOUR, OPENWORKPLACE_OUTBOUND_RECIPIENTS_PER_DAY
                                    sending limits per account (100, 500)
  OPENWORKPLACE_DNS_MX              MX records, as '10 mx1.example.net,20 mx2.example.net'
                                    (10 and the host name)
  OPENWORKPLACE_DNS_MODE            inline (the default) or delegated
  OPENWORKPLACE_DNS_HOSTED_ZONE     the zone delegated records point into
  OPENWORKPLACE_DNS_SPF_INCLUDE     the name to put in SPF include: (none: v=spf1 mx)
  OPENWORKPLACE_DNS_WEB_HOST        the host of MTA-STS policies (the host name)
  OPENWORKPLACE_DNS_JMAP_HOST       the JMAP SRV target (none)
  OPENWORKPLACE_DNS_MTA_STS_ID      the MTA-STS policy id (1)
  RUST_LOG                          log filter (info)";

#[derive(Parser)]
#[command(name = "openworkplace", version, about = "OpenWorkplace server and admin command", after_help = SETTINGS)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Bring the database schema up to date, as its owner, and give the runtime role
    /// its privileges. Run this before serve, and again after an upgrade.
    Migrate,
    /// Run the SMTP receiver and the web listener.
    Serve,
    /// Ask the server running with these settings whether it is ready (`/readyz`), and
    /// exit 1 if not.
    Healthcheck,
    /// Tenants.
    #[command(subcommand)]
    Tenant(TenantCommand),
    /// Accounts.
    #[command(subcommand)]
    Account(AccountCommand),
    /// Invitations to sign up on the embedded hub.
    #[command(subcommand)]
    Invite(InviteCommand),
    /// A tenant's organisation: who administers sharing, and who holds its keys.
    #[command(subcommand)]
    Org(OrgCommand),
    /// Delivery addresses.
    #[command(subcommand)]
    Address(AddressCommand),
    /// The server's binding secret.
    #[command(subcommand)]
    BindingKey(BindingKeyCommand),
    /// The server's outbound secret.
    #[command(subcommand)]
    OutboundKey(OutboundKeyCommand),
    /// DKIM signing keys.
    #[command(subcommand)]
    Dkim(DkimCommand),
    /// Accounts' Kith identities.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Device keys and their signed receive-key records.
    #[command(subcommand)]
    Device(DeviceCommand),
    /// FOR TRIALS ONLY: a throwaway identity with its secrets in plain files.
    #[command(subcommand)]
    Trial(TrialCommand),
    /// Read mail with a device key. Decryption happens in this process.
    #[command(subcommand)]
    Mail(MailCommand),
    /// DNS records of a mail domain.
    #[command(subcommand)]
    Dns(DnsCommand),
}

#[derive(Subcommand)]
enum TenantCommand {
    /// Create a tenant and print its id.
    Create,
}

#[derive(Subcommand)]
enum InviteCommand {
    /// Print a link that lets one person sign up, once.
    Create {
        /// How many days it can be used.
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u16).range(1..=90))]
        days: u16,
    },
}

#[derive(Subcommand)]
enum OrgCommand {
    /// List an account's identity as an administrator of its tenant. It may set up
    /// shared mailboxes and have the organisation sign their managers; it reads nothing
    /// by that.
    Admin {
        /// The account.
        #[arg(long)]
        account: AccountId,
    },
    /// Show a tenant's organisation, its custody and its recovery choice.
    Show {
        /// The tenant.
        #[arg(long)]
        tenant: TenantId,
    },
    /// Choose who will hold the organisation keys once administrators can: admins_only
    /// (company admins only) or cartertech_share (CarterTech also keeps a recovery
    /// share). Without --accept-warning it prints the warning and changes nothing.
    Recovery {
        /// The tenant.
        #[arg(long)]
        tenant: TenantId,
        /// admins_only or cartertech_share.
        #[arg(long)]
        choice: String,
        /// The warning of the choice was read and accepted.
        #[arg(long)]
        accept_warning: bool,
    },
}

#[derive(Subcommand)]
enum AccountCommand {
    /// Create an account and print its id.
    Create {
        /// The tenant.
        #[arg(long)]
        tenant: TenantId,
    },
}

#[derive(Subcommand)]
enum AddressCommand {
    /// Give an account a delivery address and print the address's mailbox id.
    Add {
        /// The account.
        #[arg(long)]
        account: AccountId,
        /// The address.
        address: EmailAddress,
        /// File its mail only in the address's mailbox, not also in Inbox.
        #[arg(long)]
        no_inbox: bool,
    },
}

#[derive(Subcommand)]
enum DeviceCommand {
    /// Make a device key in a new file readable only by you.
    New {
        /// The file to create.
        file: PathBuf,
    },
    /// Register signed Kith receive-key records, so that new mail is sealed to them.
    /// Each must be signed by an active device of the account's identity.
    Add {
        /// The account.
        #[arg(long)]
        account: AccountId,
        /// Files holding a record, or a list of them.
        #[arg(required = true)]
        records: Vec<PathBuf>,
    },
}

#[derive(Subcommand)]
enum BindingKeyCommand {
    /// Make a binding secret in a new file readable only by you. Keep it out of the
    /// database and its backups.
    New {
        /// The file to create.
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum OutboundKeyCommand {
    /// Make an outbound secret in a new file readable only by you. Keep it out of the
    /// database and its backups.
    New {
        /// The file to create.
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum DkimCommand {
    /// Make the RSA-2048 and Ed25519 keys of a domain and print their records.
    Generate {
        /// The tenant that holds the domain.
        #[arg(long)]
        tenant: TenantId,
        /// The domain.
        domain: String,
    },
    /// Print a domain's DKIM records.
    Show {
        /// The domain.
        domain: String,
    },
}

#[derive(Subcommand)]
enum IdentityCommand {
    /// Bind an account to a Kith identity, for good.
    Bind {
        /// The account.
        #[arg(long)]
        account: AccountId,
        /// The identity. Check it with its owner: its keys will read the mail.
        #[arg(long)]
        did: String,
        /// Its key log (what `kith kel` prints). Without it, the hub's is fetched.
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// Take a newer key log, which must extend the one held.
    Update {
        /// The account.
        #[arg(long)]
        account: AccountId,
        /// The key log. Without it, the hub's is fetched.
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// List the keys new mail is sealed to.
    Show {
        /// The account.
        #[arg(long)]
        account: AccountId,
    },
}

#[derive(Subcommand)]
enum TrialCommand {
    /// Make an identity in a new directory (log.json, record.json, device.key,
    /// signer.json) and print its DID. For trials only.
    New {
        /// The directory to create.
        dir: PathBuf,
    },
    /// Revoke the trial identity's device in its log.json. For trials only.
    Revoke {
        /// The directory.
        dir: PathBuf,
    },
}

#[derive(Args)]
struct Reader {
    /// The account.
    #[arg(long)]
    account: AccountId,
    /// The device key file.
    #[arg(long)]
    device: PathBuf,
}

#[derive(Subcommand)]
enum MailCommand {
    /// List messages, newest first.
    List {
        #[command(flatten)]
        reader: Reader,
        /// At most this many (up to 500).
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Only messages older than this one.
        #[arg(long)]
        before: Option<EmailId>,
    },
    /// Show one message: safe text, and every remote reference that was blocked.
    Show {
        /// The message.
        id: EmailId,
        #[command(flatten)]
        reader: Reader,
        /// Also write the sanitized HTML to this new file.
        #[arg(long)]
        html: Option<PathBuf>,
    },
}

#[derive(Args)]
struct Claim {
    /// The domain.
    domain: String,
    /// The ownership token printed by an earlier `dns records`.
    #[arg(long)]
    token: Option<String>,
    /// The domain key printed by an earlier `dns records`.
    #[arg(long)]
    key: Option<String>,
}

#[derive(Subcommand)]
enum DnsCommand {
    /// Print the records to publish. Without --token and --key, new ones are made.
    Records(Claim),
    /// Ask real DNS whether the records are published.
    Check(Claim),
}

async fn run(command: Command, env: &Env) -> Result<ExitCode, Error> {
    let mut out = std::io::stdout().lock();
    match command {
        Command::Migrate => admin::migrate(env, &mut out).await?,
        Command::Serve => serve::run(env).await?,
        Command::Healthcheck => healthcheck::run(env, &mut out).await?,
        Command::Tenant(TenantCommand::Create) => admin::create_tenant(env, &mut out).await?,
        Command::Invite(InviteCommand::Create { days }) => {
            admin::create_invitation(env, days, &mut out).await?;
        }
        Command::Account(AccountCommand::Create { tenant }) => {
            admin::create_account(env, tenant, &mut out).await?;
        }
        Command::Org(OrgCommand::Admin { account }) => {
            custody::add_admin(env, account, &mut out).await?;
        }
        Command::Org(OrgCommand::Show { tenant }) => {
            custody::show(env, tenant, &mut out).await?;
        }
        Command::Org(OrgCommand::Recovery {
            tenant,
            choice,
            accept_warning,
        }) => custody::recovery(env, tenant, &choice, accept_warning, &mut out).await?,
        Command::Address(AddressCommand::Add {
            account,
            address,
            no_inbox,
        }) => admin::add_address(env, account, &address, !no_inbox, &mut out).await?,
        Command::Device(DeviceCommand::New { file }) => {
            let public = device::create(&file)?;
            writeln!(out, "{}", device::public_name(&public))?;
        }
        Command::Device(DeviceCommand::Add { account, records }) => {
            identity::add_records(env, account, &records, &mut out).await?;
        }
        Command::BindingKey(BindingKeyCommand::New { file }) => device::create_binding_key(&file)?,
        Command::OutboundKey(OutboundKeyCommand::New { file }) => {
            // The same form as the binding key: 32 random bytes.
            device::create_binding_key(&file)?;
        }
        Command::Dkim(DkimCommand::Generate { tenant, domain }) => {
            outbound::generate(env, tenant, &domain, &mut out).await?;
        }
        Command::Dkim(DkimCommand::Show { domain }) => {
            outbound::show(env, &domain, &mut out).await?;
        }
        Command::Identity(IdentityCommand::Bind { account, did, log }) => {
            identity::bind(env, account, &did, log.as_deref(), &mut out).await?;
        }
        Command::Identity(IdentityCommand::Update { account, log }) => {
            identity::update(env, account, log.as_deref(), &mut out).await?;
        }
        Command::Identity(IdentityCommand::Show { account }) => {
            identity::show(env, account, &mut out).await?;
        }
        Command::Trial(TrialCommand::New { dir }) => writeln!(out, "{}", trial::create(&dir)?)?,
        Command::Trial(TrialCommand::Revoke { dir }) => trial::revoke(&dir)?,
        Command::Mail(MailCommand::List {
            reader,
            limit,
            before,
        }) => mail::list(env, reader.account, &reader.device, limit, before, &mut out).await?,
        Command::Mail(MailCommand::Show { id, reader, html }) => {
            let html = html.as_deref();
            mail::show(env, reader.account, &reader.device, id, html, &mut out).await?;
        }
        Command::Dns(DnsCommand::Records(claim)) => {
            let (token, key) = (claim.token.as_deref(), claim.key.as_deref());
            dns::records(env, &claim.domain, token, key, &mut out).await?;
        }
        Command::Dns(DnsCommand::Check(claim)) => {
            let (token, key) = (claim.token.as_deref(), claim.key.as_deref());
            if !dns::check(env, &claim.domain, token, key, &mut out).await? {
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[tokio::main]
async fn main() -> ExitCode {
    // Usage errors exit 2 here.
    let cli = Cli::parse();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    match run(cli.command, &Env::from_process()).await {
        Ok(code) => code,
        Err(e) => {
            // The text may quote DNS data or a path the user typed.
            let text = terminal::line(&e.to_string());
            let _ = writeln!(std::io::stderr(), "openworkplace: {text} [{}]", e.code());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_consistent_and_takes_the_documented_forms() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let account = AccountId([3; 16]).to_string();
        let id = EmailId(7).to_string();
        for line in [
            vec!["migrate"],
            vec!["serve"],
            vec!["healthcheck"],
            vec!["tenant", "create"],
            vec!["invite", "create", "--days", "3"],
            vec!["org", "admin", "--account", &account],
            vec![
                "org",
                "show",
                "--tenant",
                "00000000000000000000000000000000",
            ],
            vec![
                "org",
                "recovery",
                "--tenant",
                "00000000000000000000000000000000",
                "--choice",
                "admins_only",
                "--accept-warning",
            ],
            vec!["device", "new", "key"],
            vec!["device", "add", "--account", &account, "record.json"],
            vec!["binding-key", "new", "file"],
            vec![
                "identity",
                "bind",
                "--account",
                &account,
                "--did",
                "did:kith:a",
            ],
            vec![
                "identity",
                "update",
                "--account",
                &account,
                "--log",
                "log.json",
            ],
            vec!["identity", "show", "--account", &account],
            vec!["outbound-key", "new", "file"],
            vec![
                "dkim",
                "generate",
                "--tenant",
                "00000000000000000000000000000000",
                "example.com",
            ],
            vec!["dkim", "show", "example.com"],
            vec!["trial", "new", "dir"],
            vec!["trial", "revoke", "dir"],
            vec!["mail", "list", "--account", &account, "--device", "key"],
            vec![
                "mail",
                "show",
                &id,
                "--account",
                &account,
                "--device",
                "key",
            ],
            vec!["dns", "records", "example.com"],
            vec!["dns", "check", "example.com", "--token", "x"],
        ] {
            let args = std::iter::once("openworkplace").chain(line.iter().copied());
            assert!(Cli::try_parse_from(args).is_ok(), "{line:?}");
        }
    }
}
