//! Command lines (RFC 5321 section 4.1). Strict: no space after `FROM:` or `TO:`, ASCII
//! only, and local parts are opaque.

use openworkplace_types::address::is_domain;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Ehlo(String),
    Helo(String),
    Mail {
        /// `None` for `<>`.
        from: Option<String>,
        size: Option<u64>,
    },
    Rcpt {
        /// The local part as written, without quotes.
        local: String,
        domain: String,
    },
    Data,
    Rset,
    Noop,
    Quit,
    Vrfy,
    StartTls,
    /// A command this server knows and does not implement.
    NotImplemented,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    Unknown,
    Syntax,
    Path,
    Parameter,
}

fn atext(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&c)
}

fn helo_argument(s: &str) -> bool {
    let literal = s
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .is_some_and(|ip| {
            let ip = ip.strip_prefix("IPv6:").unwrap_or(ip);
            ip.parse::<std::net::IpAddr>().is_ok()
        });
    literal || is_domain(s.strip_suffix('.').unwrap_or(s))
}

/// Split `local@domain>rest`, after the `<` and any source route.
fn mailbox(s: &str) -> Option<(String, String, &str)> {
    let (local, rest) = if let Some(quoted) = s.strip_prefix('"') {
        let mut local = String::new();
        let mut chars = quoted.char_indices();
        loop {
            let (i, c) = chars.next()?;
            match c {
                '"' => break (local, quoted.get(i + 1..)?),
                '\\' => local.push(chars.next().map(|(_, c)| c).filter(|c| !c.is_control())?),
                c if !c.is_control() => local.push(c),
                _ => return None,
            }
        }
    } else {
        let at = s.find('@')?;
        let local = s.get(..at)?;
        if !local
            .split('.')
            .all(|a| !a.is_empty() && a.bytes().all(atext))
        {
            return None;
        }
        (local.to_owned(), s.get(at..)?)
    };
    let (domain, rest) = rest.strip_prefix('@')?.split_once('>')?;
    (local.len() <= 64 && is_domain(domain)).then(|| (local, domain.to_owned(), rest))
}

/// A local part and a domain.
type Mailbox = (String, String);

/// `<path>` and what follows it.
fn path(s: &str) -> Result<(Option<Mailbox>, &str), Bad> {
    let mut s = s.strip_prefix('<').ok_or(Bad::Path)?;
    if let Some(rest) = s.strip_prefix('>') {
        return Ok((None, rest));
    }
    // An obsolete source route is accepted and ignored (RFC 5321 appendix C).
    if s.starts_with('@') {
        let (route, rest) = s.split_once(':').ok_or(Bad::Path)?;
        if !route
            .split(',')
            .all(|hop| hop.strip_prefix('@').is_some_and(is_domain))
        {
            return Err(Bad::Path);
        }
        s = rest;
    }
    let (local, domain, rest) = mailbox(s).ok_or(Bad::Path)?;
    if s.len() - rest.len() > 255 {
        return Err(Bad::Path);
    }
    Ok((Some((local, domain)), rest))
}

fn parameters(rest: &str) -> Result<Vec<&str>, Bad> {
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    let rest = rest.strip_prefix(' ').ok_or(Bad::Syntax)?;
    Ok(rest.split(' ').filter(|p| !p.is_empty()).collect())
}

fn quoted(local: &str) -> String {
    if local
        .split('.')
        .all(|a| !a.is_empty() && a.bytes().all(atext))
    {
        local.to_owned()
    } else {
        format!("\"{}\"", local.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .and_then(|_| s.get(prefix.len()..))
}

/// Parse one line, without its CRLF.
pub(crate) fn parse(line: &[u8]) -> Result<Command, Bad> {
    if !line.iter().all(|b| (b' '..=b'~').contains(b)) {
        return Err(Bad::Syntax);
    }
    let line = std::str::from_utf8(line).map_err(|_| Bad::Syntax)?;
    let (verb, argument) = line.split_once(' ').unwrap_or((line, ""));
    let bare = |command| {
        if argument.trim().is_empty() {
            Ok(command)
        } else {
            Err(Bad::Syntax)
        }
    };
    Ok(match verb.to_ascii_uppercase().as_str() {
        verb @ ("EHLO" | "HELO") => {
            let name = argument.trim_end();
            if !helo_argument(name) {
                return Err(Bad::Syntax);
            }
            if verb == "EHLO" {
                Command::Ehlo(name.to_owned())
            } else {
                Command::Helo(name.to_owned())
            }
        }
        "MAIL" => {
            let rest = strip_prefix_ignore_case(argument, "FROM:").ok_or(Bad::Syntax)?;
            let (mailbox, rest) = path(rest)?;
            let mut size = None;
            let mut body = false;
            for parameter in parameters(rest)? {
                let (key, value) = parameter.split_once('=').ok_or(Bad::Parameter)?;
                if key.eq_ignore_ascii_case("SIZE") && size.is_none() {
                    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(Bad::Parameter);
                    }
                    // A number too large to hold is certainly over the limit.
                    size = Some(value.parse().unwrap_or(u64::MAX));
                } else if key.eq_ignore_ascii_case("BODY")
                    && !body
                    && (value.eq_ignore_ascii_case("7BIT")
                        || value.eq_ignore_ascii_case("8BITMIME"))
                {
                    body = true;
                } else {
                    return Err(Bad::Parameter);
                }
            }
            Command::Mail {
                from: mailbox.map(|(local, domain)| format!("{}@{domain}", quoted(&local))),
                size,
            }
        }
        "RCPT" => {
            let rest = strip_prefix_ignore_case(argument, "TO:").ok_or(Bad::Syntax)?;
            let (mailbox, rest) = path(rest)?;
            let (local, domain) = mailbox.ok_or(Bad::Path)?;
            if !parameters(rest)?.is_empty() {
                return Err(Bad::Parameter);
            }
            Command::Rcpt { local, domain }
        }
        "DATA" => bare(Command::Data)?,
        "RSET" => bare(Command::Rset)?,
        "QUIT" => bare(Command::Quit)?,
        "NOOP" => Command::Noop,
        "VRFY" => Command::Vrfy,
        "STARTTLS" => bare(Command::StartTls)?,
        "AUTH" | "BDAT" | "EXPN" | "HELP" | "TURN" | "ETRN" => Command::NotImplemented,
        _ => return Err(Bad::Unknown),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rcpt(local: &str, domain: &str) -> Result<Command, Bad> {
        Ok(Command::Rcpt {
            local: local.into(),
            domain: domain.into(),
        })
    }

    #[test]
    fn parses_paths_and_parameters() {
        assert_eq!(
            parse(b"mail from:<a.b@x.example> SIZE=12 BODY=8BITMIME"),
            Ok(Command::Mail {
                from: Some("a.b@x.example".into()),
                size: Some(12)
            })
        );
        assert_eq!(
            parse(b"MAIL FROM:<>"),
            Ok(Command::Mail {
                from: None,
                size: None
            })
        );
        assert_eq!(
            parse(b"MAIL FROM:<\"a b\"@x.example>"),
            Ok(Command::Mail {
                from: Some("\"a b\"@x.example".into()),
                size: None
            })
        );
        // Percent hacks and source routes are never a way to relay.
        assert_eq!(
            parse(b"RCPT TO:<x%other.example@here.example>"),
            rcpt("x%other.example", "here.example")
        );
        assert_eq!(
            parse(b"RCPT TO:<@here.example,@b.example:x@other.example>"),
            rcpt("x", "other.example")
        );
        assert_eq!(
            parse(b"RCPT TO:<\"x@other.example\"@here.example>"),
            rcpt("x@other.example", "here.example")
        );
    }

    #[test]
    fn refuses_loose_syntax() {
        for (line, want) in [
            (&b"MAIL FROM: <a@x.example>"[..], Bad::Path),
            (b"MAIL FROM:a@x.example", Bad::Path),
            (b"MAIL FROM:<a@x.example>SIZE=1", Bad::Syntax),
            (b"MAIL FROM:<a@x.example> RET=FULL", Bad::Parameter),
            (b"MAIL FROM:<a@x.example> SIZE=1 SIZE=1", Bad::Parameter),
            (b"MAIL FROM:<a@x.example> BODY=BINARYMIME", Bad::Parameter),
            (b"RCPT TO:<>", Bad::Path),
            (b"RCPT TO:<postmaster>", Bad::Path),
            (b"RCPT TO:<a@x.example> NOTIFY=NEVER", Bad::Parameter),
            (b"RCPT TO:<a@x.example>>", Bad::Syntax),
            (b"RCPT TO:<a b@x.example>", Bad::Path),
            (b"RCPT TO:<a@[127.0.0.1]>", Bad::Path),
            (b"EHLO", Bad::Syntax),
            (b"EHLO a b", Bad::Syntax),
            (b"EHLO evil)(", Bad::Syntax),
            (b"EHLO caf\xc3\xa9.example", Bad::Syntax),
            (b"DATA now", Bad::Syntax),
            (b"FOO", Bad::Unknown),
            (b"", Bad::Unknown),
            (b"NOOP\0", Bad::Syntax),
        ] {
            assert_eq!(parse(line), Err(want), "{}", String::from_utf8_lossy(line));
        }
        assert!(parse(b"EHLO [IPv6:::1]").is_ok());
        assert!(parse(b"EHLO [127.0.0.1]").is_ok());
    }
}
