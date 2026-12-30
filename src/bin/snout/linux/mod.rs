//! A janela do Linux, com desenho próprio: fala direto com o gerenciador de janelas e pinta cada ponto, como o Snout faz no Windows. As contas que levaram a isso estão em `docs/linux.md`.

mod actions;
mod arrow;
mod brush;
mod bus;
mod canvas;
mod carry;
mod choice;
mod combo;
mod dates;
mod desk;
mod field;
mod form;
mod glance;
mod gnome;
mod keys;
mod letters;
mod line;
mod makers;
mod menu;
mod names;
mod outside;
mod panel;
mod pictures;
mod png;
mod popup;
mod portal;
mod programs;
mod roll;
mod screen;
mod settings;
mod sheet;
mod signs;
mod strokes;
mod trash;
mod tray;
mod view;
mod voice;
mod wait;
mod watch;
mod wayland;
mod window;
mod wire;
mod work;
mod x11;

use desk::Desk;
use outside::Outside;
use screen::{News, Post, Screen};
use settings::Settings;
use snout::client::Client;
use snout::protocol::PIPE;
use snout::{shelf, sieve};
use std::ffi::OsStr;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use voice::Voice;
use watch::Watch;
use window::{Window, Wish};

/// O nome do Snout para o resto da área de trabalho. É também o do arquivo que o põe no menu de programas, e é por ele que a janela ganha o ícone.
const APP: &str = "io.github.thomassolcia.Snout";
const APP_PATH: &str = "/io/github/thomassolcia/Snout";
/// O que é só entre um Snout e outro.
const APP_FACE: &str = "io.github.thomassolcia.Snout";
/// O nome de quem espera a tecla e mostra o ícone.
const WAITER: &str = "io.github.thomassolcia.Snout.Wait";
/// O aviso para todas as janelas fecharem.
const QUIT: &str = "Quit";
/// Traz a janela que já está aberta, ou abre uma.
const CALL: &str = "--call";
const WAIT: &str = "--wait";

/// Onde está o programa. Depois de uma atualização, o sistema diz que o arquivo de quem já estava aberto foi apagado, e o novo está no mesmo lugar.
fn myself() -> Option<PathBuf> {
    living(std::env::current_exe().ok()?)
}

fn living(path: PathBuf) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    let name = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    let path = PathBuf::from(OsStr::from_bytes(name));
    path.exists().then_some(path)
}

/// O Wayland, se a sessão for dele, ou o X. O `SNOUT_TELA=x11` escolhe à mão, para comparar os dois na mesma sessão.
fn connect(post: &Post, settings: &Settings) -> io::Result<Box<dyn Screen>> {
    let (size, is_wide) = (settings.size, settings.is_wide);
    let is_x11 = std::env::var("SNOUT_TELA").is_ok_and(|name| name == "x11");
    let has_wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if has_wayland && !is_x11 {
        match wayland::open(post.clone(), size, is_wide) {
            Ok(screen) => return Ok(Box::new(screen)),
            Err(error) if std::env::var_os("DISPLAY").is_none() => return Err(error),
            Err(_) => {}
        }
    }
    Ok(Box::new(x11::open(post.clone(), settings)?))
}

/// Por onde se fala com o serviço. Uma versão de teste conversa com um só dela.
fn pipe() -> String {
    std::env::var("SNOUT_CANAL").unwrap_or_else(|_| PIPE.to_owned())
}

fn grant(wish: Wish, screen: &mut dyn Screen, post: &Post) -> io::Result<()> {
    match wish {
        Wish::Title(title) => screen.title(&title),
        Wish::Cursor(cursor) => screen.cursor(cursor),
        Wish::Act(deed) => screen.act(deed),
        Wish::Open(from, side, size) => screen.open(from, side, size),
        Wish::Close(left) => screen.close(left),
        Wish::Copy(clip) => screen.copy(clip),
        Wish::Drag(clip, tag) => screen.drag(clip, tag),
        Wish::Paste => screen.paste(),
        Wish::Away(rows, is_forever) => trash::away(rows, is_forever, post),
        Wish::Carry(job, meter) => carry::start(job, meter, post),
        Wish::Rise(token) => return screen.rise(token),
        Wish::Outside(swap) => outside::change(shelf::home(), swap, post),
        Wish::Wake => outside::wake(),
        Wish::Latest(ask) => {
            let post = post.clone();
            std::thread::spawn(move || {
                let told = snout::client::news(&pipe(), &ask.words, &ask.without);
                post.send(News::Latest(ask.serial, told.ok()));
            });
        }
    }
    Ok(())
}

/// Desenha o que mudou. O que o sistema ainda não deixa desenhar fica para a próxima volta.
fn paint(window: &mut Window, screen: &mut dyn Screen, watch: &mut Watch) -> io::Result<()> {
    if window.is_dirty && window.is_ready {
        window.place();
        window.hold();
        window.need();
        if let Some(dots) = screen.sheet(0, window.dots(), &mut false)? {
            window.draw(dots);
            screen.show(0)?;
            window.is_dirty = false;
            watch.drawn(window.is_answered());
        }
    }
    for at in 0..window.menus.len() {
        if window.stale[at] {
            let mut is_clear = true;
            let room = window.menus[at].room;
            if let Some(dots) = screen.sheet(at + 1, room, &mut is_clear)? {
                window.draw_menu(at, dots, is_clear);
                screen.show(at + 1)?;
                window.stale[at] = false;
            }
        }
    }
    Ok(())
}

/// Dorme até alguém mandar alguma coisa ou o tempo passar. Diz quem acordou.
fn sleep(fds: &[RawFd], rest: Option<std::time::Duration>) -> Vec<bool> {
    let watch = |fd: &RawFd| libc::pollfd {
        fd: *fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut all: Vec<_> = fds.iter().map(watch).collect();
    let rest = rest.map_or(-1, |rest| rest.as_millis() as i32 + 1);
    // SAFETY: a lista tem o tamanho informado.
    unsafe { libc::poll(all.as_mut_ptr(), all.len() as libc::nfds_t, rest) };
    all.iter().map(|one| one.revents != 0).collect()
}

/// Liga ou desliga a conversa com o leitor de tela, e conta a ele o que mudou.
fn speak(voice: &mut Option<Voice>, window: &mut Window) {
    if voice.is_some() != window.reader.is_some() {
        *voice = window.reader.as_deref().and_then(|at| Voice::open(at).ok());
        window.reader = window.reader.take().filter(|_| voice.is_some());
    }
    if voice
        .as_mut()
        .is_some_and(|voice| voice.tell(window).is_err())
    {
        (*voice, window.reader) = (None, None);
    }
}

pub fn run() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some(sieve::SIEVE) => return sieve::sieve(),
        Some(sieve::HAND) => return sieve::hand(),
        Some(WAIT) => return wait::run(),
        Some(CALL) if wait::call() => return Ok(()),
        _ => {}
    }
    snout::memory::share_one_heap();
    let (post, letters) = Post::new()?;
    let home = shelf::home();
    let needs_waiter = Outside::load(&home).needs_waiter();
    let settings = Settings::load(&home);
    let mut screen = connect(&post, &settings)?;
    let screen = &mut *screen;
    let bell = post.clone();
    let client = Client::start(pipe(), move || bell.ring());
    let mut window = Window::new(client, post.clone(), home, settings)?;
    let mut watch = Watch::default();
    window.desk = Desk::open();
    if needs_waiter && let Some(desk) = &mut window.desk {
        desk.seek_waiter();
    }
    let mut voice: Option<Voice> = None;
    let mut news = Vec::new();
    while !window.is_over {
        while let Some(wish) = window.wishes.pop_front() {
            grant(wish, screen, &post)?;
        }
        paint(&mut window, screen, &mut watch)?;
        screen.flush()?;
        speak(&mut voice, &mut window);
        let rest = if screen.is_waiting() {
            Some(std::time::Duration::ZERO)
        } else {
            let voice = voice.as_ref().and_then(Voice::rest);
            [window.rest(), voice].into_iter().flatten().min()
        };
        // Quem não está no ar leva um número que o sistema pula.
        let desk = window.desk.as_ref().map_or(-1, Desk::fd);
        let fds = [
            screen.fd(),
            post.bell(),
            desk,
            voice.as_ref().map_or(-1, Voice::fd),
        ];
        let woken = sleep(&fds, rest);
        if woken[0] || screen.is_waiting() {
            screen.read(&mut news)?;
        }
        if woken[1] {
            post.hush();
            news.extend(letters.try_iter());
            window.arrived();
        }
        if woken[2] {
            window.listen();
        }
        if woken[3]
            && voice
                .as_mut()
                .is_some_and(|voice| voice.read(&mut window).is_err())
        {
            (voice, window.reader) = (None, None);
        }
        for one in news.drain(..) {
            watch.heard(&one);
            window.take(one);
        }
        window.tick(!woken.contains(&true));
    }
    window.finish();
    drop(window);
    stay(screen, &post, &mut news)
}

/// Quem copiou aqui e fechou a janela ainda espera colar. No Linux o que se copia mora em quem copiou, e por isso o programa fica, sem janela nenhuma, até alguém copiar outra coisa. Fica também até acabar de copiar, mover ou excluir os arquivos que mandaram.
fn stay(screen: &mut dyn Screen, post: &Post, news: &mut Vec<News>) -> io::Result<()> {
    if !screen.is_owner() && !work::is_busy() {
        return Ok(());
    }
    screen.vanish();
    snout::memory::give_back();
    while screen.is_owner() || work::is_busy() {
        screen.flush()?;
        // Quem termina toca a campainha um instante antes de acabar mesmo.
        let soon = work::is_busy().then_some(std::time::Duration::from_millis(200));
        let now = screen.is_waiting().then_some(std::time::Duration::ZERO);
        let rest = now.or(soon);
        sleep(&[screen.fd(), post.bell()], rest);
        post.hush();
        screen.read(news)?;
        news.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn programa_atualizado_continua_no_mesmo_lugar() {
        let folder = std::env::temp_dir().join(format!("snout-lugar-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("snout");
        let old = folder.join("snout (deleted)");
        assert_eq!(living(old.clone()), None);
        fs::write(&path, "").unwrap();
        assert_eq!(living(path.clone()), Some(path.clone()));
        assert_eq!(living(old), Some(path));
        fs::remove_dir_all(folder).unwrap();
    }

    /// O sistema liga a janela ao ícone e ao menu de programas pelo nome, e um engano aqui não dá erro nenhum.
    #[test]
    fn atalho_do_menu_tem_o_nome_que_a_janela_usa() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/linux");
        let text = fs::read_to_string(format!("{folder}/{APP}.desktop")).unwrap();
        for line in [format!("Icon={APP}"), format!("StartupWMClass={APP}")] {
            assert!(text.lines().any(|one| one == line), "falta {line}");
        }
    }
}
