//! A escolha de quem busca pelo navegador, antes de valer: o que falta nela, o que a tela diz e o que se faz com a senha. A tela é de cada sistema.

use snout::text::Text;
use snout::web::{self, Config, LONGEST, SHORTEST, Secret};
use std::io;

/// O que falta para a escolha valer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    Port,
    Password,
}

/// A escolha que está na tela. A senha vazia deixa a que já existe, e só falta se a rede for atendida.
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

/// O que está errado com a escolha, na linha de baixo.
pub fn missing(t: &Text, flaw: Flaw, password: &str) -> &'static str {
    match flaw {
        Flaw::Port => t.web_bad_port,
        Flaw::Password if password.is_empty() => t.web_need,
        Flaw::Password if password.chars().count() < SHORTEST => t.web_short,
        Flaw::Password => t.web_long,
    }
}

/// A regra da senha, embaixo do campo dela.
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

/// O endereço que serve neste computador, esteja a rede atendida ou não.
pub fn here(config: &Config) -> String {
    format!("http://127.0.0.1:{}/", config.port)
}

/// Faz a escolha valer, com a senha nova se há uma. Devolve o que ficou valendo.
pub fn settle(mut config: Config, password: &str) -> io::Result<Config> {
    if !password.is_empty() {
        config.secret = Some(Secret::new(password)?);
    }
    web::change(&config)?;
    Ok(config)
}

/// Por que não deu. O `why` é o que o sistema diz do erro.
pub fn trouble(t: &Text, port: u16, error: &io::Error, why: &str) -> String {
    // O Windows guarda algumas portas para ele, e aí a resposta é que falta permissão.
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
    fn escolha_da_tela_e_conferida() {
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
    fn rede_so_e_atendida_com_senha() {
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
    fn senha_recusada_diz_mais_do_que_a_regra_acima() {
        for t in BOTH {
            for password in ["", "curta", &"ã".repeat(LONGEST)] {
                let line = missing(t, Flaw::Password, password);
                assert_ne!(line, rule(t, &Config::default()), "{password}");
            }
        }
    }
}
