//! The choice about searching from the browser, before it takes effect: what it is missing, what the screen says and what is done with the password. The screen belongs to each system.

use snout::text::Text;
use snout::web::{self, Config, LONGEST, SHORTEST, Secret};
use std::io;

/// What is missing for the choice to take effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    Port,
    Password,
}

/// The choice on screen. An empty password keeps the existing one, and it is only missing if the network is to be served.
pub fn wanted(
    before: &Config,
    [is_on, is_open]: [bool; 2],
    port: &str,
    password: &str,
) -> Result<Config, Flaw> {
    let port = port.trim().parse().ok().filter(|port| *port >= 1024);
    let port = port.ok_or(Flaw::Port)?;
    let is_missing = is_open && before.secret.is_none() && password.is_empty();
    if is_missing || !(password.is_empty() || is_good(password)) {
        return Err(Flaw::Password);
    }
    Ok(Config {
        is_on,
        is_open,
        port,
        secret: before.secret.clone(),
    })
}

fn is_good(password: &str) -> bool {
    password.chars().count() >= SHORTEST && password.len() <= LONGEST
}

/// What is wrong with the choice, on the bottom line.
pub fn missing(t: &Text, flaw: Flaw, password: &str) -> &'static str {
    match flaw {
        Flaw::Port => t.web_bad_port,
        Flaw::Password if password.is_empty() => t.web_need,
        Flaw::Password if password.chars().count() < SHORTEST => t.web_short,
        Flaw::Password => t.web_long,
    }
}

/// The password rule, below its field.
pub fn rule(t: &Text, config: &Config) -> &'static str {
    if config.secret.is_some() {
        t.web_keep
    } else {
        t.web_least
    }
}

pub fn state(t: &Text, config: &Config) -> String {
    if config.is_on {
        t.web_where.replace('*', &config.address())
    } else {
        t.web_is_off.to_owned()
    }
}

/// The address that works on this computer, whether the network is served or not.
pub fn here(config: &Config) -> String {
    format!("http://127.0.0.1:{}/", config.port)
}

/// Makes the choice take effect, with the new password if there is one. Returns what took effect.
pub fn settle(mut config: Config, password: &str) -> io::Result<Config> {
    if !password.is_empty() {
        config.secret = Some(Secret::new(password)?);
    }
    web::change(&config)?;
    Ok(config)
}

/// Why it did not work. `why` is what the system says about the error.
pub fn trouble(t: &Text, port: u16, error: &io::Error, why: &str) -> String {
    // Windows reserves some ports for itself, and then the answer is that permission is missing.
    let is_kept = cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied;
    if is_kept || error.kind() == io::ErrorKind::AddrInUse {
        t.web_taken.replace('*', &port.to_string())
    } else {
        t.web_failed.replace('*', why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn choice_on_screen_is_checked() {
        let before = Config::default();
        let read = |port| wanted(&before, [true, false], port, "");
        assert_eq!(read(" 8080 ").unwrap().port, 8080);
        for port in ["", "80", "0", "65536", "-1", "abc"] {
            assert_eq!(read(port), Err(Flaw::Port), "{port}");
        }
        assert!(is_good("açaí com") && !is_good("curta") && !is_good(&"a".repeat(129)));
        let t = BOTH[0];
        assert_eq!(state(t, &before), t.web_is_off);
        let on = read("8080").unwrap();
        assert!(state(t, &on).ends_with(&here(&on)));
        let taken = trouble(t, 8080, &io::ErrorKind::AddrInUse.into(), "motivo");
        assert!(taken.contains("8080"));
        let other = trouble(t, 8080, &io::ErrorKind::TimedOut.into(), "motivo");
        assert!(!other.contains("8080") && other.contains("motivo") && !other.contains('*'));
    }

    #[test]
    fn network_is_only_served_with_a_password() {
        let none = Config::default();
        let ask = |before: &Config, is_open, password| {
            wanted(before, [true, is_open], "8321", password).map(|_| ())
        };
        assert_eq!(ask(&none, true, ""), Err(Flaw::Password));
        assert_eq!(ask(&none, true, "curta"), Err(Flaw::Password));
        assert_eq!(ask(&none, false, "curta"), Err(Flaw::Password));
        assert_eq!(ask(&none, true, "bem comprida"), Ok(()));
        let has_one = Config {
            secret: Some(Secret::new("bem comprida").unwrap()),
            ..Config::default()
        };
        assert_eq!(ask(&has_one, true, ""), Ok(()));
        let kept = wanted(&has_one, [true, true], "8321", "").unwrap();
        assert_eq!(kept.secret, has_one.secret);
    }

    #[test]
    fn refused_password_says_more_than_the_rule_above() {
        for t in BOTH {
            for password in ["", "curta", &"ã".repeat(LONGEST)] {
                let line = missing(t, Flaw::Password, password);
                assert_ne!(line, rule(t, &Config::default()), "{password}");
            }
        }
    }
}
