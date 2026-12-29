//! A busca pelo navegador de ponta a ponta: uma conexão de verdade, só neste computador, e um serviço de faz de conta atrás dela.
#![cfg(windows)]

#[path = "comum/pasta.rs"]
mod pasta;

use snout::web::{Config, Secret, Site};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

struct Place {
    folder: PathBuf,
    port: u16,
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Place {
    fn new(name: &str, password: Option<&str>) -> Self {
        let name = format!("snout-navegador-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(folder.join("fotos")).unwrap();
        std::fs::write(folder.join(r"fotos\praia & sol.jpg"), [7; 2000]).unwrap();
        std::fs::write(folder.join("contrato.txt"), "um segredo").unwrap();
        let pipe = format!(r"\\.\pipe\{name}");
        let (from, to) = (folder.clone(), pipe.clone());
        std::thread::spawn(move || pasta::serve(from, &to, |_| {}));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = Config {
            is_on: true,
            is_open: password.is_some(),
            port,
            secret: password.map(|password| Secret::new(password).unwrap()),
        };
        // As pastas fora da busca de quem roda os testes não contam.
        let site = Site::new(&config, &pipe, r"Software\Snout-que-nao-existe");
        std::thread::spawn(move || site.serve(&listener));
        Self { folder, port }
    }

    fn send(&self, raw: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        out
    }

    fn get(&self, target: &str, more: &str) -> String {
        let port = self.port;
        self.send(&format!(
            "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n{more}\r\n"
        ))
    }

    /// O serviço de faz de conta ainda pode estar lendo a pasta.
    fn found(&self, target: &str, more: &str) -> String {
        for _ in 0..200 {
            let answer = self.get(target, more);
            if answer.contains("contrato.txt") {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("a busca não respondeu: {}", self.get(target, more));
    }
}

#[test]
fn busca_responde_no_navegador_e_para_programas() {
    let place = Place::new("aberta", None);
    let page = place.found("/", "");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.contains("praia &amp; sol.jpg"));
    let data = place.get("/?s=ext:jpg&j=1", "");
    assert!(data.contains("\"totalResults\":1,") && data.contains("\"size\":\"2000\""));
    // Só o nome e o lugar: o que há dentro não sai nem se descobre por perguntas.
    let inside = place.get("/?q=content:segredo&json=1", "");
    assert!(inside.starts_with("HTTP/1.1 400 ") && !inside.contains("contrato"));
    for path in [
        "/contrato.txt",
        "/fotos/praia%20&%20sol.jpg",
        "/C:/Windows/win.ini",
    ] {
        assert!(place.get(path, "").starts_with("HTTP/1.1 404 "), "{path}");
    }
    // Outra página com um endereço que aponta para cá.
    let port = place.port;
    let foreign = place.send(&format!(
        "GET / HTTP/1.1\r\nHost: mal.exemplo:{port}\r\n\r\n"
    ));
    assert!(foreign.starts_with("HTTP/1.1 403 ") && !foreign.contains("contrato"));
    assert!(
        place
            .send("qualquer coisa\r\n\r\n")
            .starts_with("HTTP/1.1 400 ")
    );
    let head = place.send(&format!(
        "HEAD / HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
    ));
    assert!(head.starts_with("HTTP/1.1 200 ") && head.ends_with("\r\n\r\n"));
}

#[test]
fn com_senha_nada_aparece_antes_dela() {
    let place = Place::new("trancada", Some("praia-2024"));
    let login = place.get("/?q=contrato", "");
    assert!(login.starts_with("HTTP/1.1 401 ") && login.contains("type=\"password\""));
    assert!(!login.contains("contrato"), "{login}");
    let data = place.get("/?q=contrato&j=1", "Cookie: snout=0000\r\n");
    assert!(data.starts_with("HTTP/1.1 401 ") && !data.contains("contrato"));
    let enter = |password: &str| {
        let body = format!("senha={password}");
        let (port, len) = (place.port, body.len());
        place.send(&format!(
            "POST /entrar HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: {len}\r\n\r\n{body}"
        ))
    };
    let wrong = enter("errada");
    assert!(wrong.starts_with("HTTP/1.1 401 ") && !wrong.contains("Set-Cookie"));
    let right = enter("praia-2024");
    assert!(right.starts_with("HTTP/1.1 303 "), "{right}");
    let cookie = right.split("Set-Cookie: ").nth(1).unwrap();
    let cookie = format!("Cookie: {}\r\n", cookie.split(';').next().unwrap());
    assert!(place.found("/", &cookie).contains("/sair"));
    let port = place.port;
    let leave = format!("POST /sair HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: 0\r\n");
    assert!(
        place
            .send(&format!("{leave}{cookie}\r\n"))
            .starts_with("HTTP/1.1 303 ")
    );
    assert!(place.get("/", &cookie).starts_with("HTTP/1.1 401 "));
}
