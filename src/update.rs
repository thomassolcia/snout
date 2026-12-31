//! Whether there is a version of Snout newer than this one.
//!
//! On GitHub the address of the latest version leads to the page of that version, which ends in its number. So it is enough to ask where the address leads: no page is read, and nothing about the user or the files goes along.

use crate::prefs;
use std::fmt;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the versions are. A test build can look somewhere else.
const SITE: &str = match option_env!("SNOUT_SITE") {
    Some(other) if cfg!(debug_assertions) => other,
    _ => concat!(env!("CARGO_PKG_REPOSITORY"), "/releases"),
};

/// When it last asked, in seconds since 1970, and what it heard.
const ASKED: &str = "UpdateAsked";
const FOUND: &str = "UpdateFound";
/// The version the user said "Not now" to.
const PASSED: &str = "UpdatePassed";

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;

/// The three numbers in one, in the order that makes the newer version the larger number.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Version(u32);

impl Version {
    pub fn this() -> Self {
        Self::read(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0))
    }

    /// Only takes three plain numbers. A test version, such as `0.2.0-beta`, is announced to no one.
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut next = |most: u32| -> Option<u32> {
            let part: &str = parts.next()?;
            let is_plain = part.bytes().all(|b| b.is_ascii_digit());
            part.parse().ok().filter(|n: &u32| is_plain && *n <= most)
        };
        let [major, minor, patch] = [next(0xFF)?, next(0xFFF)?, next(0xFFF)?];
        parts
            .next()
            .is_none()
            .then_some(Self(major << 24 | minor << 12 | patch))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(all) = self;
        write!(f, "{}.{}.{}", all >> 24, all >> 12 & 0xFFF, all & 0xFFF)
    }
}

fn now() -> u32 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs() as u32)
}

/// Whether it is time to ask again.
pub fn is_due(key: &str) -> bool {
    is_due_at(key, now())
}

fn is_due_at(key: &str, now: u32) -> bool {
    // A clock that went back would otherwise leave it waiting for a day that takes years to come.
    let rest = prefs::number(key, ASKED).and_then(|last| now.checked_sub(last));
    rest.is_none_or(|rest| rest >= DAY)
}

/// The latest version, if it is newer than this one.
pub fn newer(key: &str) -> Option<Version> {
    let found = prefs::number(key, FOUND).map(Version);
    found.filter(|found| *found > Version::this())
}

/// The same, unless the user already said "Not now" to it.
pub fn waiting(key: &str) -> Option<Version> {
    newer(key).filter(|found| prefs::number(key, PASSED) != Some(found.0))
}

pub fn pass(key: &str, version: Version) -> io::Result<()> {
    prefs::keep(key, PASSED, Some(version.0))
}

/// Asks which version is the latest, and keeps the answer.
pub fn check(key: &str) -> io::Result<()> {
    check_at(key, SITE, now())
}

fn check_at(key: &str, site: &str, now: u32) -> io::Result<()> {
    // Before the answer comes, so another window does not ask the same thing.
    prefs::keep(key, ASKED, Some(now))?;
    match latest(site) {
        Ok(found) => prefs::keep(key, FOUND, found.map(|found| found.0)),
        Err(error) => {
            prefs::keep(key, ASKED, Some(now.saturating_sub(DAY - HOUR)))?;
            Err(error)
        }
    }
}

/// `None` if no version has been published.
fn latest(site: &str) -> io::Result<Option<Version>> {
    let (status, address) = net::follow(&format!("{site}/latest"))?;
    match status {
        200..=299 | 404 => {
            let name = address.rsplit_once("/tag/").map(|(_, name)| name);
            Ok(name.and_then(Version::read))
        }
        // A site in trouble says nothing about the versions, and what was already known still holds.
        _ => Err(refused(status)),
    }
}

fn refused(status: u32) -> io::Error {
    io::Error::other(format!("the site answered {status}"))
}

/// The page to open in the browser.
pub fn page() -> String {
    format!("{SITE}/latest")
}

#[cfg(windows)]
pub use setup::{ARGUMENT, answer, installer};

/// The network stays in a process of its own. Its libraries take up as much memory as the whole window, and would never leave it.
#[cfg(windows)]
mod setup {
    use super::*;
    use crate::setup::SETTINGS;
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};

    /// What makes this program ask, instead of opening the window. With a version after it, downloads its installer.
    pub const ARGUMENT: &str = "--update";
    const NAME: &str = "snout-setup.exe";
    const PART: &str = "snout-setup.part";

    fn folder() -> PathBuf {
        std::env::temp_dir().join("snout-update")
    }

    /// Where the downloaded installer is.
    pub fn installer() -> PathBuf {
        folder().join(NAME)
    }

    pub fn answer(mut args: impl Iterator<Item = String>) -> io::Result<()> {
        if let Some(version) = args.next() {
            let version = Version::read(&version).ok_or(io::ErrorKind::InvalidInput)?;
            return download(SITE, version, &folder());
        }
        sweep(&folder());
        let old = waiting(SETTINGS);
        let result = check(SETTINGS);
        if waiting(SETTINGS) != old {
            prefs::announce();
        }
        result
    }

    /// Takes away what the last update left. An installer that is still open stays.
    fn sweep(folder: &Path) {
        for name in [NAME, PART] {
            _ = fs::remove_file(folder.join(name));
        }
        _ = fs::remove_dir(folder);
    }

    /// The installer only gets its name after arriving whole.
    pub fn download(site: &str, version: Version, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let part = folder.join(PART);
        let result = receive(&format!("{site}/download/v{version}/{NAME}"), &part)
            .and_then(|()| fs::rename(&part, folder.join(NAME)));
        if result.is_err() {
            _ = fs::remove_file(&part);
        }
        result
    }

    fn receive(url: &str, to: &Path) -> io::Result<()> {
        let mut reply = net::ask(net::GET, url)?;
        if reply.status() != 200 {
            return Err(refused(reply.status()));
        }
        let size = reply.size();
        let (mut file, mut buffer) = (File::create(to)?, vec![0; 64 << 10]);
        let (mut total, mut is_program) = (0, false);
        loop {
            let count = reply.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            // The first two letters of every Windows program. A login page of a hotel network also answers 200.
            if total == 0 {
                is_program = buffer[..count].starts_with(b"MZ");
            }
            file.write_all(&buffer[..count])?;
            total += count as u64;
        }
        if !is_program || size.is_some_and(|size| size != total) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::super::tests::site;
        use super::*;

        fn scratch(name: &str) -> PathBuf {
            std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()))
        }

        fn reply(size: usize, body: &str) -> String {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}")
        }

        #[test]
        fn installer_arrives_whole_and_leaves_later() {
            let folder = scratch("baixa");
            let version = Version::read("0.2.0").unwrap();
            // GitHub keeps the files elsewhere, and the first address only leads there.
            let (at, asked) = site(vec![
                "HTTP/1.1 302 Found\r\nLocation: /arquivo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
                reply(8, "MZprog\r\n"),
            ]);
            download(&at, version, &folder).unwrap();
            assert_eq!(fs::read(folder.join(NAME)).unwrap(), b"MZprog\r\n");
            assert!(!folder.join(PART).exists());
            let asked: Vec<String> = asked.iter().collect();
            assert_eq!(asked[0], "GET /download/v0.2.0/snout-setup.exe HTTP/1.1");
            assert_eq!(asked[1], "GET /arquivo HTTP/1.1");
            sweep(&folder);
            assert!(!folder.exists());
        }

        #[test]
        fn what_is_not_a_whole_installer_does_not_stay() {
            let folder = scratch("baixa-errado");
            let version = Version::read("0.2.0").unwrap();
            let gone = "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\nMZ";
            for wrong in [
                reply(20, "MZprog"),
                reply(13, "<html></html>"),
                reply(0, ""),
                gone.into(),
            ] {
                let (at, _) = site(vec![wrong.clone()]);
                assert!(download(&at, version, &folder).is_err(), "{wrong}");
                assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "{wrong}");
            }
            fs::remove_dir(&folder).unwrap();
        }
    }
}

#[cfg(windows)]
mod net {
    use crate::pipe::wide;
    use std::ffi::c_void;
    use std::io;
    use windows_sys::Win32::Networking::WinHttp::*;
    use windows_sys::core::{PCWSTR, w};

    pub const GET: PCWSTR = w!("GET");
    const HEAD: PCWSTR = w!("HEAD");
    /// To find the name, to connect, to send and to hear each piece of the answer, in milliseconds.
    const PATIENCE: [i32; 4] = [10_000, 10_000, 15_000, 30_000];

    struct Handle(*mut c_void);

    impl Handle {
        fn new(raw: *mut c_void) -> io::Result<Self> {
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(raw))
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: it is ours and leaves only here.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// An answer whose start has already arrived. The request goes first, then the connection and the session it belongs to.
    pub struct Reply(Handle, #[expect(dead_code)] [Handle; 2]);

    fn check(ok: i32) -> io::Result<()> {
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Where an address leads after all the redirects, and how the last one answered.
    pub fn follow(url: &str) -> io::Result<(u32, String)> {
        let reply = ask(HEAD, url)?;
        Ok((reply.status(), reply.address()?))
    }

    pub fn ask(verb: PCWSTR, url: &str) -> io::Result<Reply> {
        let url = wide(url);
        let mut parts = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            ..Default::default()
        };
        // SAFETY: the texts end in zero and live during the calls. The parts of the address point inside `url`, with the sizes the first call gives. Each handle has a single owner.
        unsafe {
            check(WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts))?;
            let host =
                std::slice::from_raw_parts(parts.lpszHostName, parts.dwHostNameLength as usize);
            let host: Vec<u16> = host.iter().copied().chain([0]).collect();
            let session = Handle::new(WinHttpOpen(
                w!("Snout"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            ))?;
            let [name, connect, send, hear] = PATIENCE;
            check(WinHttpSetTimeouts(session.0, name, connect, send, hear))?;
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0))?;
            let is_secure = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                verb,
                parts.lpszUrlPath,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                if is_secure { WINHTTP_FLAG_SECURE } else { 0 },
            ))?;
            check(WinHttpSendRequest(
                request.0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
                0,
            ))?;
            check(WinHttpReceiveResponse(request.0, std::ptr::null_mut()))?;
            Ok(Reply(request, [connection, session]))
        }
    }

    impl Reply {
        fn number<T: Default>(&self, what: u32) -> Option<T> {
            let (mut value, mut size) = (T::default(), size_of::<T>() as u32);
            // SAFETY: the destination has the size given, and the handle is ours.
            let ok = unsafe {
                WinHttpQueryHeaders(
                    self.0.0,
                    what,
                    std::ptr::null(),
                    (&raw mut value).cast(),
                    &mut size,
                    std::ptr::null_mut(),
                )
            };
            (ok != 0).then_some(value)
        }

        pub fn status(&self) -> u32 {
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            self.number(what).unwrap_or_default()
        }

        /// How much the site says it is going to send.
        pub fn size(&self) -> Option<u64> {
            self.number(WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64)
        }

        fn address(&self) -> io::Result<String> {
            let mut size = 0;
            // SAFETY: the first call only says how many bytes are needed, and the second receives a buffer of that size.
            unsafe {
                WinHttpQueryOption(
                    self.0.0,
                    WINHTTP_OPTION_URL,
                    std::ptr::null_mut(),
                    &mut size,
                );
                let mut url = vec![0u16; (size as usize).div_ceil(2)];
                let to = url.as_mut_ptr().cast();
                check(WinHttpQueryOption(
                    self.0.0,
                    WINHTTP_OPTION_URL,
                    to,
                    &mut size,
                ))?;
                let end = url.iter().position(|unit| *unit == 0).unwrap_or(url.len());
                Ok(String::from_utf16_lossy(&url[..end]))
            }
        }

        /// The next piece of the content. Zero is the end.
        pub fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            let mut count = 0;
            // SAFETY: the destination has the size given, and the handle is ours.
            let ok = unsafe {
                WinHttpReadData(
                    self.0.0,
                    to.as_mut_ptr().cast(),
                    to.len() as u32,
                    &mut count,
                )
            };
            check(ok)?;
            Ok(count as usize)
        }
    }
}

/// A secure connection is too much code for one question a day, and every Linux desktop already has a program that does it.
#[cfg(unix)]
mod net {
    use std::io;
    use std::process::{Command, Stdio};

    /// Where an address leads after all the redirects, and how the last one answered.
    pub fn follow(url: &str) -> io::Result<(u32, String)> {
        match curl(url) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => wget(url),
            result => result,
        }
    }

    fn run(command: &mut Command) -> io::Result<std::process::Output> {
        command.env("LC_ALL", "C").stdin(Stdio::null()).output()
    }

    fn strange() -> io::Error {
        io::ErrorKind::InvalidData.into()
    }

    pub fn curl(url: &str) -> io::Result<(u32, String)> {
        let mut command = Command::new("curl");
        command.args(["--silent", "--head", "--location", "--max-time", "30"]);
        command.args(["--user-agent", "Snout", "--output", "/dev/null"]);
        command.args(["--write-out", "%{http_code} %{url_effective}", "--", url]);
        let out = run(&mut command)?;
        if !out.status.success() {
            return Err(io::Error::other("curl could not reach the site"));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let (status, address) = text.split_once(' ').ok_or_else(strange)?;
        Ok((status.parse().map_err(|_| strange())?, address.to_owned()))
    }

    /// It has no way to say only the last address, but tells each step of the way.
    pub fn wget(url: &str) -> io::Result<(u32, String)> {
        let mut command = Command::new("wget");
        command.args(["--spider", "--server-response", "--tries=1", "--timeout=30"]);
        command.args(["--user-agent=Snout", "--", url]);
        let out = run(&mut command)?;
        let text = String::from_utf8_lossy(&out.stderr);
        let (mut status, mut address) = (None, url);
        for line in text.lines().map(str::trim) {
            if line.starts_with("HTTP/") {
                status = line.split(' ').nth(1).and_then(|code| code.parse().ok());
            } else if let Some(next) = line.strip_prefix("Location: ") {
                // After it wget may write that it is going there.
                address = next.split(' ').next().unwrap_or(next);
            }
        }
        let status = status.ok_or_else(|| io::Error::other("wget could not reach the site"))?;
        Ok((status, address.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    /// A site that gives these answers, in order, one per connection. Returns its address and the first line of each request.
    pub fn site(replies: Vec<String>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let (tell, asked) = channel();
        std::thread::spawn(move || {
            for reply in replies {
                let mut stream = listener.accept().unwrap().0;
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                _ = tell.send(lines.next().unwrap().unwrap());
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                _ = stream.write_all(reply.as_bytes());
            }
        });
        (at, asked)
    }

    fn to(address: &str) -> String {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {address}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    }

    fn end(status: &str) -> String {
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    }

    fn version(text: &str) -> Version {
        Version::read(text).unwrap()
    }

    #[test]
    fn versions_are_read_and_compared_by_number() {
        assert_eq!(version("v0.2.0").to_string(), "0.2.0");
        assert_eq!(version("255.4095.4095").to_string(), "255.4095.4095");
        // As text, 0.10.0 would come before 0.9.0.
        for (old, new) in [
            ("0.1.0", "0.1.1"),
            ("0.9.0", "0.10.0"),
            ("0.99.99", "1.0.0"),
        ] {
            assert!(version(old) < version(new));
        }
        for wrong in [
            "",
            "v",
            "0.2",
            "0.2.0.1",
            "0.2.0-beta",
            "0.2.x",
            "+0.2.0",
            "0.+2.0",
            "256.0.0",
            "0.4096.0",
            "../../0.2.0",
        ] {
            assert_eq!(Version::read(wrong), None, "{wrong}");
        }
        assert_eq!(Version::this().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn asks_once_a_day_even_with_the_clock_moved() {
        let key = &TestKey::new("versao-dia").0;
        let start = 1_800_000_000;
        assert!(is_due_at(key, start));
        prefs::keep(key, ASKED, Some(start)).unwrap();
        assert!(!is_due_at(key, start));
        assert!(!is_due_at(key, start + DAY - 1));
        assert!(is_due_at(key, start + DAY));
        assert!(is_due_at(key, start - HOUR));
    }

    #[test]
    fn newer_version_waits_until_the_user_passes_it() {
        let key = &TestKey::new("versao-nova").0;
        let (at, asked) = site(vec![to("/releases/tag/v99.0.0"), end("200 OK")]);
        assert_eq!(waiting(key), None);
        check_at(key, &at, 1_800_000_000).unwrap();
        assert_eq!(asked.recv().unwrap(), "HEAD /latest HTTP/1.1");
        assert_eq!(waiting(key), Some(version("99.0.0")));
        assert!(!is_due_at(key, 1_800_000_000));

        pass(key, version("99.0.0")).unwrap();
        assert_eq!(waiting(key), None);
        // Whoever goes looking for it still finds it, and the one after it is announced again.
        assert_eq!(newer(key), Some(version("99.0.0")));
        prefs::keep(key, FOUND, Some(version("99.0.1").0)).unwrap();
        assert_eq!(waiting(key), Some(version("99.0.1")));
    }

    #[test]
    fn this_version_and_older_ones_are_not_announced() {
        let key = &TestKey::new("versao-igual").0;
        for old in [env!("CARGO_PKG_VERSION"), "0.0.1"] {
            prefs::keep(key, FOUND, Some(version(old).0)).unwrap();
            assert_eq!(newer(key), None, "{old}");
        }
    }

    #[test]
    fn project_without_versions_has_nothing_new() {
        let key = &TestKey::new("versao-nenhuma").0;
        // GitHub leads to the list when there is none, and does not find a private project.
        for replies in [
            vec![to("/releases"), end("200 OK")],
            vec![end("404 Not Found")],
        ] {
            let (at, _) = site(replies);
            check_at(key, &at, 1_800_000_000).unwrap();
            assert_eq!(newer(key), None);
        }
    }

    /// What was already known is not lost, and it tries again in an hour instead of the next day.
    #[test]
    fn site_in_trouble_changes_nothing() {
        let key = &TestKey::new("versao-falha").0;
        prefs::keep(key, FOUND, Some(version("99.0.0").0)).unwrap();
        let start = 1_800_000_000;
        let (busy, _) = site(vec![end("503 Service Unavailable")]);
        let closed = "http://127.0.0.1:1";
        for at in [busy.as_str(), closed] {
            assert!(check_at(key, at, start).is_err(), "{at}");
            assert_eq!(newer(key), Some(version("99.0.0")));
            assert!(!is_due_at(key, start + HOUR - 1));
            assert!(is_due_at(key, start + HOUR));
        }
    }

    /// Someone may only have one of the two.
    #[cfg(unix)]
    #[test]
    fn both_programs_find_where_the_address_leads() {
        for ask in [net::curl, net::wget] {
            let (at, _) = site(vec![to("/tag/v0.2.0"), end("200 OK")]);
            let (status, address) = ask(&format!("{at}/latest")).unwrap();
            assert_eq!(
                (status, address.ends_with("/tag/v0.2.0")),
                (200, true),
                "{address}"
            );
            let (at, _) = site(vec![end("404 Not Found")]);
            assert_eq!(ask(&format!("{at}/latest")).unwrap().0, 404);
            assert!(ask("http://127.0.0.1:1/latest").is_err());
        }
    }
}
