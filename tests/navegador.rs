//! A busca pelo navegador de ponta a ponta: uma conexão de verdade, só neste computador, e um serviço de faz de conta atrás dela.

#[path = "comum/pasta.rs"]
mod pasta;

use snout::web::{Config, Secret, Site};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PASSWORD: &str = "praia-2024";

/// Ela como fica guardada, feita com o OpenSSL e só mil voltas. As seiscentas mil de verdade levam segundos num Snout sem otimização no Linux.
fn secret() -> Secret {
    let hash = [
        0x85, 0xe5, 0x2a, 0x54, 0x4c, 0xc0, 0xc1, 0x49, 0x68, 0xb7, 0xb1, 0xbb, 0x7c, 0xb3, 0x56,
        0xa7, 0xe6, 0x17, 0x2f, 0x68, 0x6a, 0x2b, 0x5e, 0x22, 0x9a, 0xe5, 0x9a, 0x39, 0xa4, 0x2f,
        0x59, 0xaf,
    ];
    let raw = [&b"0123456789abcdef"[..], &1000u32.to_le_bytes(), &hash].concat();
    Secret::decode(&raw).unwrap()
}

struct Place {
    folder: PathBuf,
    pipe: String,
    port: u16,
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
        _ = std::fs::remove_dir_all(self.far());
        _ = std::fs::remove_file(pasta::index(&self.pipe));
        // O canal só é um arquivo no Linux.
        _ = std::fs::remove_file(&self.pipe);
    }
}

impl Place {
    fn new(name: &str, is_locked: bool) -> Self {
        Self::with(name, is_locked, |_| {})
    }

    /// Com mais o que `add` puser na pasta antes de o serviço a ler.
    fn with(name: &str, is_locked: bool, add: fn(&Path)) -> Self {
        let name = format!("snout-navegador-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(folder.join("fotos")).unwrap();
        std::fs::write(folder.join("fotos/praia & sol.jpg"), [7; 2000]).unwrap();
        std::fs::write(folder.join("contrato.txt"), "um segredo").unwrap();
        add(&folder);
        let pipe = if cfg!(windows) {
            format!(r"\\.\pipe\{name}")
        } else {
            folder.with_extension("canal").to_str().unwrap().to_owned()
        };
        let (from, to) = (folder.clone(), pipe.clone());
        std::thread::spawn(move || pasta::serve(from, &to, |_| {}));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = Config {
            is_on: true,
            is_open: is_locked,
            port,
            secret: is_locked.then(secret),
        };
        // As pastas fora da busca de quem roda os testes não contam.
        let site = Site::new(&config, &pipe, "Snout-que-nao-existe");
        std::thread::spawn(move || site.serve(&listener));
        Self { folder, pipe, port }
    }

    /// A pasta que faz o papel de uma de rede.
    fn far(&self) -> PathBuf {
        self.folder.with_extension("longe")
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

    fn try_password(&self, password: &str) -> String {
        let body = format!("senha={password}");
        let (port, len) = (self.port, body.len());
        self.send(&format!(
            "POST /entrar HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: {len}\r\n\r\n{body}"
        ))
    }

    /// Entra com a senha certa e devolve o que mostrar nos pedidos seguintes.
    fn enter(&self) -> String {
        let right = self.try_password(PASSWORD);
        assert!(right.starts_with("HTTP/1.1 303 "), "{right}");
        let cookie = right.split("Set-Cookie: ").nth(1).unwrap();
        format!("Cookie: {}\r\n", cookie.split(';').next().unwrap())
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
    let place = Place::new("aberta", false);
    let page = place.found("/", "");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.contains("praia &amp; sol.jpg"));
    let data = place.get("/?s=ext:jpg&j=1", "");
    assert!(data.contains("\"totalResults\":1,") && data.contains("\"size\":\"2000\""));
    // Só o nome e o lugar: o que há dentro não sai nem se descobre por perguntas.
    let inside = place.get("/?q=content:segredo&json=1", "");
    assert!(inside.starts_with("HTTP/1.1 400 ") && !inside.contains("contrato"));
    // Nem o que aconteceu nos discos, nem quais são eles.
    for path in [
        "/contrato.txt",
        "/fotos/praia%20&%20sol.jpg",
        "/C:/Windows/win.ini",
        "/etc/passwd",
        "/recentes",
        "/latest",
        "/discos",
        "/disks",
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

/// As pastas de rede são de quem as pôs na busca. Sem senha, quem pergunta pode ser qualquer conta deste computador, e o serviço pensaria que é ela.
#[cfg(windows)]
#[test]
fn pasta_de_rede_so_aparece_com_senha() {
    for is_locked in [false, true] {
        let name = if is_locked { "rede-com" } else { "rede-sem" };
        let place = Place::new(name, is_locked);
        let cookie = if is_locked {
            place.enter()
        } else {
            String::new()
        };
        place.found("/", &cookie);
        // Para o serviço tanto faz onde ela fica: o que conta é que foi a janela que mandou.
        let far = place.far();
        std::fs::create_dir_all(&far).unwrap();
        std::fs::write(far.join("ferias na rede.jpg"), "mar").unwrap();
        std::fs::write(far.join("contrato.txt"), "um segredo").unwrap();
        let mut stream = snout::pipe::connect(&place.pipe).unwrap();
        let folders = [far.to_str().unwrap().to_owned()];
        snout::client::share(&mut stream, &folders, false).unwrap();
        for question in [
            "/?q=ferias",
            "/?q=ferias&j=1",
            "/?q=ext:jpg&sort=size&ascending=0",
        ] {
            let answer = place.get(question, &cookie);
            assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
            assert_eq!(answer.contains("ferias na rede"), is_locked, "{answer}");
        }
        // Quem só vê o contrato daqui não pode descobrir que há outro igual na rede, nem pela conta de quantos são.
        for question in [
            "/?q=repetidos:&j=1",
            "/?q=arquivo:c%C3%B3pias:2&j=1",
            "/?q=child:%3Cdupe:%20contrato%3E&j=1",
        ] {
            let answer = place.get(question, &cookie);
            assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
            let is_told = !answer.contains("\"totalResults\":0,");
            assert_eq!(is_told, is_locked, "{question}: {answer}");
        }
        let all = place.found("/?j=1&c=500", &cookie);
        assert_eq!(all.contains("longe"), is_locked, "{all}");
    }
}

#[test]
fn com_senha_nada_aparece_antes_dela() {
    let place = Place::new("trancada", true);
    let login = place.get("/?q=contrato", "");
    assert!(login.starts_with("HTTP/1.1 401 ") && login.contains("type=\"password\""));
    assert!(!login.contains("contrato"), "{login}");
    let data = place.get("/?q=contrato&j=1", "Cookie: snout=0000\r\n");
    assert!(data.starts_with("HTTP/1.1 401 ") && !data.contains("contrato"));
    let wrong = place.try_password("errada");
    assert!(wrong.starts_with("HTTP/1.1 401 ") && !wrong.contains("Set-Cookie"));
    let cookie = place.enter();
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

/// O que o Linux aceita num nome e que numa busca poderia querer dizer outra coisa.
#[cfg(unix)]
const ODD: [&str; 8] = [
    "a b",
    "(x) & <c>",
    r"C:\x",
    "a|b",
    "!a",
    "case:b",
    "50% #1+1",
    "'q'",
];

/// Cada pasta leva ao que há dentro dela e a mais nada.
#[cfg(unix)]
#[test]
fn pasta_de_nome_estranho_abre_pelo_endereco() {
    let place = Place::with("estranha", false, |folder| {
        for name in ODD {
            std::fs::create_dir(folder.join(name)).unwrap();
            std::fs::write(folder.join(name).join(format!("dentro {name}")), "").unwrap();
        }
    });
    let page = place.found("/?c=1000", "");
    let rows = page.split("<tr>").skip(2);
    let links = rows.filter_map(|row| {
        row.split_once("class=\"nome\"><a href=\"")?
            .1
            .split_once('"')
    });
    let links: Vec<_> = links.map(|(link, _)| link.replace("&amp;", "&")).collect();
    for name in ODD {
        let is_inside = |answer: &String| {
            answer.contains("\"totalResults\":1,")
                && answer.contains(&format!("dentro {name}").replace('\\', r"\\"))
        };
        let answers = links
            .iter()
            .map(|link| place.get(&format!("{link}&j=1"), ""));
        assert_eq!(answers.filter(is_inside).count(), 1, "{name}");
    }
}
