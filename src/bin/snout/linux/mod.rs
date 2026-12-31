//! The Linux window, with its own drawing: it talks directly to the window manager and paints each pixel, as Snout does on Windows. The reasoning that led to this is in `docs/how-it-works.md`.

mod actions;
mod arrow;
mod branches;
mod brush;
mod bus;
mod canvas;
mod carry;
mod choice;
mod combo;
mod dates;
mod desk;
mod drives;
mod field;
mod form;
mod glance;
mod gnome;
mod keys;
mod letters;
pub mod line;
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

use crate::tastes::{Taste, Tastes};
use crate::{asked, site};
use desk::Desk;
use outside::Outside;
use screen::{News, Post, Screen};
use settings::Settings;
use snout::client::Client;
use snout::process::myself;
use snout::protocol::PIPE;
use snout::{command, shelf, sieve, web};
use std::io;
use std::os::fd::RawFd;
use voice::Voice;
use watch::Watch;
use window::{Listed, Window, Wish};

/// Snout's name for the rest of the desktop. It is also that of the file that puts it in the application menu, and it is by it that the window gets its icon.
const APP: &str = "io.github.thomassolcia.Snout";
const APP_PATH: &str = "/io/github/thomassolcia/Snout";
/// What is only between one Snout and another.
const APP_FACE: &str = "io.github.thomassolcia.Snout";
/// The name of the one that waits for the shortcut and shows the icon.
const WAITER: &str = "io.github.thomassolcia.Snout.Wait";
/// The extra name of the window that is put away in the tray icon, and the question whether it is on screen.
const TUCKED: &str = "io.github.thomassolcia.Snout.Tucked";
const HAS_ICON: &str = "HasIcon";
/// The notice for all windows to close.
const QUIT: &str = "Quit";
/// Brings up the window that is already open, or opens one.
const CALL: &str = "--call";
const WAIT: &str = "--wait";

/// Wayland, if the session is Wayland, or X. `SNOUT_DISPLAY=x11` chooses by hand, to compare the two in the same session.
fn connect(post: &Post, settings: &Settings) -> io::Result<Box<dyn Screen>> {
    let (size, is_wide) = (settings.size, settings.is_wide);
    let is_x11 = std::env::var("SNOUT_DISPLAY").is_ok_and(|name| name == "x11");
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

/// Where the service is reached. A test build only talks to its own.
fn pipe() -> String {
    std::env::var("SNOUT_PIPE").unwrap_or_else(|_| PIPE.to_owned())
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
        Wish::Hide(size) => {
            screen.vanish(size);
            snout::memory::give_back();
        }
        Wish::Drives => {
            let post = post.clone();
            std::thread::spawn(move || post.send(News::Drives(drives::find(&pipe()).ok())));
        }
        Wish::Alter(what) => {
            let post = post.clone();
            std::thread::spawn(move || post.send(News::Altered(drives::alter(what))));
        }
        Wish::Update => {
            let post = post.clone();
            let ask = || snout::update::check(&shelf::home()).is_ok();
            std::thread::spawn(move || post.send(News::Updated(ask())));
        }
        Wish::List(path) => actions::show_list(&path, post),
        Wish::Serve(config, password) => {
            let post = post.clone();
            std::thread::spawn(move || {
                let port = config.port;
                post.send(News::Served(port, site::settle(config, &password)));
            });
        }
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

/// Draws what changed. What the system does not let be drawn yet waits for the next round.
fn paint(window: &mut Window, screen: &mut dyn Screen, watch: &mut Watch) -> io::Result<()> {
    if window.is_dirty && window.is_ready && !window.is_away() {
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

/// Sleeps until someone sends something or the time runs out. Says who woke it.
fn sleep(fds: &[RawFd], rest: Option<std::time::Duration>) -> Vec<bool> {
    let watch = |fd: &RawFd| libc::pollfd {
        fd: *fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut all: Vec<_> = fds.iter().map(watch).collect();
    let rest = rest.map_or(-1, |rest| rest.as_millis() as i32 + 1);
    // SAFETY: the list has the size given.
    unsafe { libc::poll(all.as_mut_ptr(), all.len() as libc::nfds_t, rest) };
    all.iter().map(|one| one.revents != 0).collect()
}

/// Turns the conversation with the screen reader on or off, and tells it what changed.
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

/// Serves the browser. Whoever opened it learns why it failed from the number it exits with, and it is almost always the port.
fn attend() -> ! {
    let code = web::run().map_or_else(
        |error| {
            eprintln!("snout: {error}");
            web::code(&error)
        },
        |()| 0,
    );
    std::process::exit(code)
}

pub fn run() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some(sieve::SIEVE) => return sieve::sieve(),
        Some(sieve::HAND) => return sieve::hand(),
        Some(WAIT) => return wait::run(),
        Some(web::ARGUMENT) => attend(),
        Some(CALL) if wait::call(APP) => return Ok(()),
        _ => {}
    }
    snout::memory::share_one_heap();
    let (post, letters) = Post::new()?;
    let home = shelf::home();
    // For someone who keeps the window put away in the icon, opening Snout means bringing it back.
    let is_plain = std::env::args_os().len() == 1;
    if is_plain && Tastes::load(&home).has(Taste::CloseToIcon) && wait::call(TUCKED) {
        return Ok(());
    }
    let needs_waiter = Outside::load(&home).needs_waiter();
    if web::load(&home).is_on {
        // Whoever turned this on expects it to work, even on a desktop that opens nothing at login.
        std::thread::spawn(|| myself().map(|program| web::start(&program)));
    }
    let settings = Settings::load(&home);
    let mut screen = connect(&post, &settings)?;
    let screen = &mut *screen;
    // An option it does not know must not keep the window from opening.
    let words = std::env::args_os().skip(1);
    let words = words.map(|word| word.to_string_lossy().into_owned());
    let mut asked = command::read_args(words).unwrap_or_default();
    let path = asked::list(&mut asked);
    let list = path.as_deref().map(Listed::open);
    let (list, trouble) = match list.transpose() {
        Ok(list) => (list, None),
        Err(error) => (None, Some(error)),
    };
    let bell = post.clone();
    let at = list.as_ref().map_or_else(pipe, |list| list.pipe.clone());
    let client = Client::start(at, move || bell.ring());
    let mut window = Window::new(client, post.clone(), home, settings)?;
    window.pipe = pipe();
    window.desk = Desk::open(list.is_none());
    if let Some(list) = list {
        window = window.of_list(list);
    }
    window.begin(asked);
    if let (Some(path), Some(error)) = (&path, &trouble) {
        window.tell_unlisted(path, error);
    }
    window.watch_updates();
    let mut watch = Watch::default();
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
        // One that is not running gets a number the system skips.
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
    let size = window.settings.size;
    drop(window);
    stay(screen, size, &post, &mut news)
}

/// Someone who copied here and closed the window still expects to paste. On Linux what is copied lives in whoever copied it, so the program stays, with no window at all, until someone copies something else. It also stays until it finishes copying, moving or deleting the files it was told to.
fn stay(
    screen: &mut dyn Screen,
    size: (i32, i32),
    post: &Post,
    news: &mut Vec<News>,
) -> io::Result<()> {
    if !screen.is_owner() && !work::is_busy() {
        return Ok(());
    }
    screen.vanish(size);
    snout::memory::give_back();
    while screen.is_owner() || work::is_busy() {
        screen.flush()?;
        // Whoever is finishing rings the bell a moment before really ending.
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

    /// The system links the window to the icon and the application menu by name, and a mistake here gives no error at all.
    #[test]
    fn menu_entry_has_the_name_the_window_uses() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/linux");
        let text = fs::read_to_string(format!("{folder}/{APP}.desktop")).unwrap();
        for line in [format!("Icon={APP}"), format!("StartupWMClass={APP}")] {
            assert!(text.lines().any(|one| one == line), "{line} is missing");
        }
    }
}
