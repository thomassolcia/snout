//! A busca pelo navegador, para quem quer procurar de outro aparelho ou de outro programa.
//!
//! Quem atende é um processo da pessoa, que só existe se ela ligar isto. O serviço roda como SYSTEM e não chega perto da rede. De fábrica só este computador é atendido; para atender os outros é preciso uma senha. Daqui saem nomes, pastas, tamanhos e datas, e nunca o conteúdo de um arquivo.

mod door;
mod http;
mod page;

use crate::calendar::Calendar;
use crate::format::Local;
use crate::how::{Manner, Manners};
use crate::lists;
use crate::local::divide;
use crate::pipe::wide;
use crate::prefs;
use crate::process::Process;
use crate::protocol::{MAX_ROWS, MAX_TEXT, PIPE, Search};
use crate::seek::{Trouble, seek};
use crate::setup;
use crate::text::text;
use door::{Door, Entry};
pub use door::{LONGEST, SHORTEST, Secret};
use http::{Answer, Asked, field};
use page::{List, Wish};
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows_sys::Win32::Networking::WinSock::WSAEADDRINUSE;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_SZ, RRF_RT_REG_BINARY, RegGetValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

/// O que faz o programa atender o navegador em vez de abrir a janela.
pub const ARGUMENT: &str = "--web";
/// A porta de quem não escolheu outra.
pub const PORT: u16 = 8321;
/// Classe da janela invisível de quem está atendendo. Ela só existe depois que a porta é nossa.
const WAITER: PCWSTR = w!("snout_web");
const NAME: &str = "Web";
const VERSION: u8 = 1;
/// Uma versão de teste não entra na lista do que começa com o Windows.
const RUN: &str = match option_env!("SNOUT_CHAVE") {
    Some(_) if cfg!(debug_assertions) => r"Software\Snout-teste-explorer\Run",
    _ => r"Software\Microsoft\Windows\CurrentVersion\Run",
};
const RUN_NAME: &str = "Snout Web";

/// Quantos pedidos ao mesmo tempo. Quem passa disso é desligado sem resposta.
const MOST: usize = 16;
/// Quanto um pedido pode demorar para chegar inteiro, e a resposta para sair.
const PATIENCE: Duration = Duration::from_secs(10);
const PAGE: u32 = 100;
const MOST_ROWS: u32 = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub is_on: bool,
    /// Atende os outros aparelhos da rede, e não só este computador.
    pub is_open: bool,
    pub port: u16,
    pub secret: Option<Secret>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            is_on: false,
            is_open: false,
            port: PORT,
            secret: None,
        }
    }
}

impl Config {
    fn encode(&self) -> Vec<u8> {
        let marks = self.is_on as u8 | (self.is_open as u8) << 1;
        let mut out = vec![VERSION, marks];
        out.extend(self.port.to_le_bytes());
        out.extend(self.secret.iter().flat_map(Secret::encode));
        out
    }

    fn decode(raw: &[u8]) -> Option<Self> {
        let ([VERSION, marks, low, high], secret) = raw.split_first_chunk()? else {
            return None;
        };
        let secret = Secret::decode(secret);
        Some(Self {
            is_on: marks & 1 != 0,
            // Sem senha não há como atender a rede, diga o registro o que disser.
            is_open: marks & 2 != 0 && secret.is_some(),
            port: Some(u16::from_le_bytes([*low, *high])).filter(|port| *port > 0)?,
            secret,
        })
    }

    /// O endereço para escrever no navegador, deste computador ou de outro.
    pub fn address(&self) -> String {
        let name = std::env::var("COMPUTERNAME").ok().filter(|_| self.is_open);
        let name = name.map_or("127.0.0.1".to_owned(), |name| name.to_lowercase());
        format!("http://{name}:{}/", self.port)
    }

    fn listen(&self) -> io::Result<TcpListener> {
        // O Windows deixa dois programas na mesma porta se um atende só este computador e o outro a rede toda. Quem já estava lá perderia os pedidos sem saber.
        let here = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        if TcpStream::connect_timeout(&here, Duration::from_millis(300)).is_ok() {
            return Err(io::Error::from_raw_os_error(WSAEADDRINUSE));
        }
        let place = if self.is_open {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        TcpListener::bind((place, self.port))
    }
}

/// O que esta pessoa escolheu.
pub fn load(key: &str) -> Config {
    let mut raw = [0u8; 4 + Secret::SIZE];
    let mut size = raw.len() as u32;
    // SAFETY: os textos terminam em zero, e um valor maior que o espaço dá erro em vez de transbordar.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            raw.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let config = (result == ERROR_SUCCESS).then(|| Config::decode(&raw[..size as usize]));
    config.flatten().unwrap_or_default()
}

fn save(key: &str, config: &Config) -> io::Result<()> {
    let raw = (*config != Config::default()).then(|| config.encode());
    prefs::write(key, NAME, REG_BINARY, raw.as_deref())
}

/// Faz o Windows começar a atender quando a pessoa entrar, ou deixar de fazer isso.
fn save_start(key: &str, program: Option<&Path>) -> io::Result<()> {
    let line = program.map(|program| {
        let line = format!("\"{}\" {ARGUMENT}", program.display());
        let units = wide(&line).into_iter();
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    });
    prefs::write(key, RUN_NAME, REG_SZ, line.as_deref())
}

/// Passa a valer esta escolha. Se ela não der certo, continua valendo a de antes.
pub fn change(config: &Config) -> io::Result<()> {
    let program = std::env::current_exe()?;
    let before = load(setup::SETTINGS);
    let put = |config: &Config| {
        save(setup::SETTINGS, config)?;
        stop();
        start(&program)?;
        save_start(RUN, config.is_on.then_some(&program))
    };
    put(config).inspect_err(|_| _ = put(&before))
}

/// Esquece tudo na desinstalação.
pub(crate) fn forget() {
    _ = save_start(RUN, None);
}

fn waiter() -> HWND {
    // SAFETY: o nome da classe é constante. HWND_MESSAGE é onde ficam as janelas que ninguém vê.
    unsafe { FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), WAITER, std::ptr::null()) }
}

pub fn stop() {
    setup::close(waiter);
}

/// Começa a atender, se a pessoa ligou e ninguém estiver atendendo.
pub fn start(program: &Path) -> io::Result<()> {
    if !load(setup::SETTINGS).is_on || !waiter().is_null() {
        return Ok(());
    }
    let child = Process::start(program, ARGUMENT)?;
    let start = Instant::now();
    while waiter().is_null() {
        if let Some(code) = child.result() {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        if start.elapsed() > Duration::from_secs(5) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// O processo que atende. Fica aqui até a pessoa sair do Windows ou desligar a opção.
pub fn run() -> io::Result<()> {
    let config = load(setup::SETTINGS);
    if !config.is_on {
        return Err(io::ErrorKind::NotFound.into());
    }
    let listener = config.listen()?;
    let site = Site::new(&config, PIPE, setup::SETTINGS);
    std::thread::spawn(move || site.serve(&listener));
    // SAFETY: chamadas comuns da interface do Windows, todas nesta thread. A classe usa o procedimento padrão do sistema.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: WAITER,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let (none, over) = (std::ptr::null_mut(), HWND_MESSAGE);
        let (title, more) = (std::ptr::null(), std::ptr::null());
        let window = CreateWindowExW(0, WAITER, title, 0, 0, 0, 0, 0, over, none, instance, more);
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        crate::memory::give_back();
        let mut message = MSG::default();
        // O WM_CLOSE desfaz a janela, e sem ela não há mais por que atender.
        while IsWindow(window) != 0 && GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Lê de uma conexão até um prazo que vale para o pedido inteiro. Só com o do Windows, que recomeça a cada pedaço, um pedido mandado letra por letra não acabaria nunca.
struct Timed<'a>(&'a TcpStream, Instant);

impl Read for Timed<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        self.0.read(out)
    }
}

/// Quem atende uma porta.
pub struct Site {
    port: u16,
    is_open: bool,
    pipe: String,
    /// Onde estão as pastas fora da busca desta pessoa.
    key: String,
    door: Door,
    busy: AtomicUsize,
}

impl Site {
    pub fn new(config: &Config, pipe: &str, key: &str) -> Arc<Self> {
        Arc::new(Self {
            port: config.port,
            is_open: config.is_open,
            pipe: pipe.to_owned(),
            key: key.to_owned(),
            door: Door::new(config.secret.clone().filter(|_| config.is_open)),
            busy: AtomicUsize::new(0),
        })
    }

    /// Atende até o processo acabar.
    pub fn serve(self: Arc<Self>, listener: &TcpListener) {
        // Sem senha a rede não é atendida, mesmo que alguém erre ao montar isto.
        assert!(!self.is_open || self.door.has_lock());
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if self.busy.fetch_add(1, Ordering::Relaxed) >= MOST {
                self.busy.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let site = self.clone();
            let work = std::thread::Builder::new().spawn(move || {
                _ = site.attend(&stream);
                if site.busy.fetch_sub(1, Ordering::Relaxed) == 1 {
                    crate::memory::give_back();
                }
            });
            if work.is_err() {
                self.busy.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn attend(&self, mut stream: &TcpStream) -> io::Result<()> {
        stream.set_write_timeout(Some(PATIENCE))?;
        let asked = http::read(&mut Timed(stream, Instant::now() + PATIENCE));
        let (answer, is_head) = match asked {
            Ok(asked) => (self.answer(&asked), asked.is_head),
            Err(code) => (
                Answer::html(code, page::note(text(), text().web_odd)),
                false,
            ),
        };
        answer.write(&mut stream, is_head)?;
        // Fechar com alguma coisa por ler faria o Windows jogar fora a resposta no caminho.
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut rest = Timed(stream, Instant::now() + Duration::from_millis(500));
        let mut left = 64;
        while left > 0 && rest.read(&mut [0; 1024]).is_ok_and(|len| len > 0) {
            left -= 1;
        }
        Ok(())
    }

    /// Se o endereço que o navegador usou é o deste computador. Uma página de fora pode dar ao próprio endereço o número daqui, e leria a lista como se fosse dela.
    fn is_here(&self, host: &str) -> bool {
        let (name, port) = match host.rsplit_once(':') {
            Some((name, port)) => (name, port.parse().ok()),
            None => (host, Some(80)),
        };
        ["127.0.0.1", "localhost"].contains(&name) && port == Some(self.port)
    }

    fn answer(&self, asked: &Asked) -> Answer {
        let t = text();
        let note = |code, line| Answer::html(code, page::note(t, line));
        if asked.is_foreign || (!self.is_open && !self.is_here(&asked.host)) {
            return note(403, t.web_refused);
        }
        match (&*asked.path, asked.is_post) {
            ("/estilo.css", false) => Answer {
                kind: "text/css; charset=utf-8",
                ..Answer::html(200, page::style())
            },
            ("/entrar", true) if self.door.has_lock() => {
                let password = field(&asked.form, &["senha"]).unwrap_or_default();
                match self.door.enter(password) {
                    Entry::Open(cookie) => {
                        let mut answer = Answer::go("/");
                        answer.more.push(("Set-Cookie", cookie));
                        answer
                    }
                    Entry::Wrong => Answer::html(401, page::login(t, Some(t.web_wrong))),
                    Entry::Busy => Answer::html(429, page::login(t, Some(t.web_wait))),
                }
            }
            ("/sair", true) if self.door.has_lock() => {
                let mut answer = Answer::go("/");
                let cookie = self.door.leave(&asked.cookie);
                answer.more.push(("Set-Cookie", cookie));
                answer
            }
            ("/", false) => {
                let json = field(&asked.query, &["json", "j"]);
                let is_data = json.is_some_and(|value| value != "0");
                match (self.door.knows(&asked.cookie), is_data) {
                    (true, _) => self.search(asked, is_data),
                    (false, true) => Answer::json(401, page::trouble(t.web_locked)),
                    (false, false) => Answer::html(401, page::login(t, None)),
                }
            }
            _ => note(404, t.web_missing),
        }
    }

    fn search(&self, asked: &Asked, is_data: bool) -> Answer {
        let t = text();
        let get = |names: &[&str]| field(&asked.query, names);
        let number = |names: &[&str]| get(names).and_then(|value| value.parse::<u32>().ok());
        let order = get(&["sort"]).and_then(page::order_of);
        let filter = number(&["filter"]).unwrap_or(0) as usize;
        let is_on = |manner: &Manner| get(&page::manner_name(*manner)) == Some("1");
        let on = Manner::ALL.into_iter().filter(is_on);
        let wish = Wish {
            text: get(&["search", "s", "q"]).unwrap_or_default().to_owned(),
            manners: on.fold(Manners::NONE, Manners::with),
            filter: page::kind(filter).map_or(0, |_| filter),
            order: order.unwrap_or(crate::search::Order::Name),
            is_descending: get(&["ascending"]) == Some("0"),
            first: number(&["offset", "o"]).unwrap_or(0),
            count: number(&["count", "c"]).unwrap_or(PAGE).clamp(1, MOST_ROWS),
        };
        let (code, list) = match self.look(&wish) {
            Ok(list) => (200, Ok(list)),
            Err((code, line)) => (code, Err(line)),
        };
        if is_data {
            return match list {
                Ok(list) => Answer::json(code, page::data(&list)),
                Err(line) => Answer::json(code, page::trouble(&line)),
            };
        }
        let list = list.as_ref().map_err(|line| &**line);
        Answer::html(code, page::search(t, &wish, list, self.door.has_lock()))
    }

    /// A lista, ou o número e o motivo de não haver uma.
    fn look(&self, wish: &Wish) -> Result<List, (u16, String)> {
        let t = text();
        let habits = Local::current().habits;
        if wish.text.len() > MAX_TEXT {
            return Err((400, t.web_odd.to_owned()));
        }
        // O que depende de abrir os arquivos não responde por aqui: dizer quais têm uma palavra já seria contar o que há dentro deles.
        let parts = divide(&wish.text, wish.manners, &Calendar::now(habits));
        if parts.wants.is_some() && parts.unclear.is_none() {
            return Err((400, t.web_content.to_owned()));
        }
        let broken = |_| (503, t.web_broken.to_owned());
        let search = Search {
            text: wish.text.clone(),
            manners: wish.manners,
            kind: page::kind(wish.filter).flatten(),
            order: wish.order,
            descending: wish.is_descending,
            habits,
            without: lists::excluded(&self.key).map_err(broken)?,
            // Sem senha, quem pergunta pode ser outra conta deste computador, e o que está na rede só esta pessoa tem permissão de ver.
            is_local: !self.door.has_lock(),
        };
        let program = std::env::current_exe().map_err(broken)?;
        let mut found =
            seek(&self.pipe, &program, search, None).map_err(|trouble| match trouble {
                Trouble::Offline => (503, t.offline.to_owned()),
                Trouble::Unclear(term, is_mixed) => {
                    let line = if is_mixed { t.mixed } else { t.cli_unclear };
                    (400, line.replace('*', &term))
                }
                // Esta porta só existe no Windows, onde as aberturas são contadas.
                Trouble::NoRuns => (400, t.no_runs.to_owned()),
                Trouble::Broken(error) => broken(error),
            })?;
        let mut rows = Vec::new();
        let (mut at, mut left) = (wish.first, wish.count);
        while left > 0 && at < found.total {
            let count = left.min(MAX_ROWS);
            rows.extend(found.page(at, count).map_err(broken)?);
            at = at.saturating_add(count);
            left -= count;
        }
        Ok(List {
            total: found.total,
            space: found.space,
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn secret() -> Secret {
        Secret::new("praia-2024").unwrap()
    }

    #[test]
    fn escolha_vai_e_volta_do_registro() {
        let key = TestKey::new("web");
        assert_eq!(load(&key.0), Config::default());
        let config = Config {
            is_on: true,
            is_open: true,
            port: 9000,
            secret: Some(secret()),
        };
        save(&key.0, &config).unwrap();
        assert_eq!(load(&key.0), config);
        assert!(config.address().ends_with(":9000/"));
        save(&key.0, &Config::default()).unwrap();
        assert_eq!(load(&key.0), Config::default());
    }

    #[test]
    fn sem_senha_a_rede_nao_e_atendida() {
        let mut raw = Config {
            is_on: true,
            is_open: true,
            ..Default::default()
        }
        .encode();
        let config = Config::decode(&raw).unwrap();
        assert!(config.is_on && !config.is_open);
        // Uma senha pela metade vale o mesmo que nenhuma.
        raw.extend(&secret().encode()[1..]);
        assert!(!Config::decode(&raw).unwrap().is_open);
        assert_eq!(Config::decode(&[VERSION, 1, 0, 0]), None);
        assert_eq!(Config::decode(&[9, 1, 1, 1]), None);
        assert_eq!(Config::decode(&[]), None);
        assert_eq!(Config::default().address(), "http://127.0.0.1:8321/");
    }

    fn asked(path: &str, host: &str) -> Asked {
        Asked {
            path: path.into(),
            host: host.into(),
            ..Default::default()
        }
    }

    #[test]
    fn so_o_endereco_deste_computador_e_aceito() {
        let site = Site::new(&Config::default(), "canal-que-nao-existe", setup::SETTINGS);
        for host in ["127.0.0.1:8321", "localhost:8321"] {
            assert_eq!(site.answer(&asked("/estilo.css", host)).code, 200);
            // O serviço não está lá, mas o pedido passou da porta.
            assert_eq!(site.answer(&asked("/", host)).code, 503);
        }
        for host in [
            "mal.exemplo:8321",
            "127.0.0.1",
            "localhost:80",
            "",
            "127.0.0.1:8321:1",
        ] {
            assert_eq!(site.answer(&asked("/", host)).code, 403, "{host}");
        }
        let foreign = Asked {
            is_foreign: true,
            ..asked("/", "localhost:8321")
        };
        assert_eq!(site.answer(&foreign).code, 403);
        for path in ["/entrar", "/sair"] {
            let post = Asked {
                is_post: true,
                ..asked(path, "localhost:8321")
            };
            // Sem senha não há onde entrar.
            assert_eq!(site.answer(&post).code, 404);
        }
        assert_eq!(site.answer(&asked("/../x", "localhost:8321")).code, 404);
    }

    #[test]
    fn conteudo_nao_e_respondido_pela_rede() {
        let site = Site::new(&Config::default(), "canal-que-nao-existe", setup::SETTINGS);
        for text in [
            "conteúdo:segredo",
            "content:a",
            "foto largura:>10",
            "crc32:0",
            // Escondido onde nenhum dos dois lados responderia também não passa.
            "<foto conteúdo:segredo>",
            "case:<foto (conteúdo:segredo pdf)>",
            "foto|conteúdo:segredo",
            "!<foto conteúdo:segredo>",
            "contém:conteúdo:segredo",
            "contém:<foto conteúdo:segredo>",
            "child-content:segredo",
            "arquivo:regex:conteúdo:^segredo",
            "repetidos: conteúdo:segredo",
        ] {
            let mut asked = asked("/", "localhost:8321");
            asked.query = vec![("q".into(), text.into()), ("j".into(), "1".into())];
            let answer = site.answer(&asked);
            assert_eq!(answer.code, 400, "{text}");
            assert!(answer.body.starts_with("{\"error\""), "{}", answer.body);
        }
    }
}
