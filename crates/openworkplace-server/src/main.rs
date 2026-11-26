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
mod device;
mod dns;
mod error;
mod mail;
mod serve;
mod terminal;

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
  OPENWORKPLACE_DATABASE_URL_FILE   file holding the Postgres URL (OPENWORKPLACE_DATABASE_URL
                                    is accepted only for a URL without a password)
  OPENWORKPLACE_BLOB_DIR            directory of sealed raw messages (serve, mail)
  OPENWORKPLACE_HOSTNAME            this server's mail host name (localhost)
  OPENWORKPLACE_SMTP_LISTEN         SMTP address (127.0.0.1:2525)
  OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC
                                    true to bind SMTP beyond loopback; there is no STARTTLS
  OPENWORKPLACE_SMTP_AUTH           dns (SPF, DKIM, DMARC; the default) or none
  OPENWORKPLACE_HTTP_LISTEN         loopback health endpoint (127.0.0.1:8080)
  OPENWORKPLACE_SWEEP_INTERVAL_SECS how often abandoned blobs are removed (3600)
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
    /// Run the SMTP receiver and the health endpoint.
    Serve,
    /// Tenants.
    #[command(subcommand)]
    Tenant(TenantCommand),
    /// Accounts.
    #[command(subcommand)]
    Account(AccountCommand),
    /// Delivery addresses.
    #[command(subcommand)]
    Address(AddressCommand),
    /// Device keys.
    #[command(subcommand)]
    Device(DeviceCommand),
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
    /// Register a device's public key, so that new mail is sealed to it.
    Add {
        /// The account.
        #[arg(long)]
        account: AccountId,
        /// The device key file.
        file: PathBuf,
        /// The device's name (the file name).
        #[arg(long)]
        name: Option<String>,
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
        Command::Serve => serve::run(env).await?,
        Command::Tenant(TenantCommand::Create) => admin::create_tenant(env, &mut out).await?,
        Command::Account(AccountCommand::Create { tenant }) => {
            admin::create_account(env, tenant, &mut out).await?;
        }
        Command::Address(AddressCommand::Add {
            account,
            address,
            no_inbox,
        }) => admin::add_address(env, account, &address, !no_inbox, &mut out).await?,
        Command::Device(DeviceCommand::New { file }) => {
            let public = device::create(&file)?;
            writeln!(out, "{}", device::public_name(&public))?;
        }
        Command::Device(DeviceCommand::Add {
            account,
            file,
            name,
        }) => admin::add_device(env, account, &file, name, &mut out).await?,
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
            dns::records(env, &claim.domain, token, key, &mut out)?;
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
            vec!["serve"],
            vec!["tenant", "create"],
            vec!["device", "new", "key"],
            vec!["device", "add", "--account", &account, "key"],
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
