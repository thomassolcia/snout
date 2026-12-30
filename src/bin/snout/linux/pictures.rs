//! The thumbnails of each file. Linux has a folder of them that all programs share: the photo the file manager has already shown is ready there, and the one made here serves it later.
//!
//! The name of each one is the MD5 of the file's address, and inside it goes the date it had. A file that changed has another date, and the old thumbnail no longer counts.

use super::makers::Makers;
use super::png::{self, Picture};
use snout::kind::extension;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folders by size, from the smallest to the largest.
const SIZES: [(&str, i32); 4] = [
    ("normal", 128),
    ("large", 256),
    ("x-large", 512),
    ("xx-large", 1024),
];
/// A thumbnail does not come close to this.
const MOST: u64 = 16 << 20;

const ADDRESS: &str = "Thumb::URI";
const MOMENT: &str = "Thumb::MTime";

pub struct Pictures {
    folder: PathBuf,
    /// Who makes them is only looked for when the first one is not ready.
    makers: OnceLock<Makers>,
}

impl Pictures {
    pub fn here() -> Option<Self> {
        let named = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
        let cache = named.filter(|path| path.is_absolute());
        let cache = cache.or_else(|| Some(std::env::home_dir()?.join(".cache")))?;
        Some(Self::at(cache.join("thumbnails")))
    }

    pub fn at(folder: PathBuf) -> Self {
        Self {
            folder,
            makers: OnceLock::new(),
        }
    }

    /// The thumbnail of a file, at the size that fits in `room`, or `None` if it has none. It may take seconds.
    pub fn take(&self, path: &[u8], room: (i32, i32)) -> Option<Picture> {
        let file = Path::new(std::ffi::OsStr::from_bytes(path));
        let about = fs::metadata(file).ok().filter(fs::Metadata::is_file)?;
        // A thumbnail is already its own thumbnail.
        if file.starts_with(&self.folder) {
            return Picture::read(&read(file).ok()?, room);
        }
        let (address, moment) = (address(path), about.mtime().to_string());
        let name = format!("{}.png", md5(address.as_bytes()));
        let side = room.0.max(room.1);
        for (folder, most) in SIZES {
            let raw = read(&self.folder.join(folder).join(&name)).ok();
            let raw = raw.filter(|raw| png::says(raw, MOMENT) == Some(moment.as_bytes()));
            // One smaller than its folder is the size of the file itself, and a larger one does not exist.
            let is_enough = |(wide, high): (u32, u32)| most >= side || wide.max(high) < most as u32;
            if let Some(raw) = raw.filter(|raw| png::size(raw).is_some_and(is_enough))
                && let Some(picture) = Picture::read(&raw, room)
            {
                return Some(picture);
            }
        }
        let ending = extension(path).to_ascii_lowercase();
        let makers = self.makers.get_or_init(Makers::find);
        let last = SIZES[SIZES.len() - 1];
        let (folder, most) = SIZES
            .into_iter()
            .find(|size| size.1 >= side)
            .unwrap_or(last);
        let raw = makers.make(path, &ending, most)?;
        let picture = Picture::read(&raw, room)?;
        // If the file changed along the way, the earlier date is not that of this image.
        let is_same = fs::metadata(file).is_ok_and(|now| now.mtime() == about.mtime());
        if is_same {
            let raw = png::tagged(&raw, &[(ADDRESS, &address), (MOMENT, &moment)]);
            // With nowhere to keep it, it is just made again next time.
            _ = self.keep(folder, &name, &raw);
        }
        Some(picture)
    }

    /// Saves one, which appears whole or does not appear. The folders and files are only the user's, because they show what the user has.
    fn keep(&self, folder: &str, name: &str, raw: &[u8]) -> io::Result<()> {
        let folder = self.folder.join(folder);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)?;
        let half = folder.join(format!("{name}.{}", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&half)?;
        let done = file
            .write_all(raw)
            .and_then(|()| fs::rename(&half, folder.join(name)));
        if done.is_err() {
            _ = fs::remove_file(&half);
        }
        done
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    fs::File::open(path)?.take(MOST).read_to_end(&mut raw)?;
    Ok(raw)
}

/// The address of a file, written as GLib writes it. One symbol more or less in hexadecimal would give the thumbnail another name, and nobody would find the other's.
fn address(path: &[u8]) -> String {
    let mut out = "file://".to_owned();
    for byte in path {
        if byte.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(byte) {
            out.push(char::from(*byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Here it only gives a file a name, and protects nothing.
fn md5(raw: &[u8]) -> String {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut whole = raw.to_vec();
    whole.push(0x80);
    whole.resize(whole.len().next_multiple_of(64), 0);
    if whole.len() < raw.len() + 9 {
        whole.resize(whole.len() + 64, 0);
    }
    let end = whole.len() - 8;
    whole[end..].copy_from_slice(&(raw.len() as u64 * 8).to_le_bytes());
    let mut sum = [0x6745_2301_u32, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476];
    for block in whole.as_chunks::<64>().0 {
        let words = block.as_chunks::<4>().0;
        let [mut a, mut b, mut c, mut d] = sum;
        for at in 0..64 {
            let (mixed, from) = match at / 16 {
                0 => (b & c | !b & d, at),
                1 => (d & b | !d & c, (5 * at + 1) % 16),
                2 => (b ^ c ^ d, (3 * at + 5) % 16),
                _ => (c ^ (b | !d), 7 * at % 16),
            };
            let key = (((at + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let word = u32::from_le_bytes(words[from]);
            let next = a.wrapping_add(mixed).wrapping_add(key).wrapping_add(word);
            let turned = next.rotate_left(TURNS[at / 16][at % 4]);
            (a, d, c, b) = (d, c, b, b.wrapping_add(turned));
        }
        for (all, one) in sum.iter_mut().zip([a, b, c, d]) {
            *all = all.wrapping_add(one);
        }
    }
    let bytes = sum.iter().flat_map(|part| part.to_le_bytes());
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub mod tests {
    use super::super::makers::tests::only;
    use super::super::png::tests::plain;
    use super::*;

    #[test]
    fn thumbnail_name_is_the_one_other_programs_give() {
        assert_eq!(md5(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        // Around 55, 56 and 64 characters the number of blocks changes.
        for (many, wanted) in [
            (55, "ef1772b6dff9a122358552954ad0df65"),
            (56, "3b0c8ac703f828b04c6c197006d17218"),
            (64, "014842d480b571495a4a0363793f7367"),
        ] {
            assert_eq!(md5(&b"a".repeat(many)), wanted, "{many}");
        }
        // The example from the thumbnail specification.
        let photo = address(b"/home/jens/photos/me.png");
        assert_eq!(md5(photo.as_bytes()), "c6ee772d9e49320e97ec29a7eb5b1697");
        assert_eq!(
            address("/a b/ação;#(1)+é%.jpg".as_bytes()),
            "file:///a%20b/a%C3%A7%C3%A3o%3B%23(1)+%C3%A9%25.jpg"
        );
    }

    /// A folder with a photo and a cache just for this test.
    struct Den {
        folder: PathBuf,
        photo: PathBuf,
        pictures: Pictures,
    }

    impl Den {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let photo = folder.join("praia.jpg");
            fs::write(&photo, "foto").unwrap();
            let pictures = Pictures::at(folder.join("cache"));
            Self {
                folder,
                photo,
                pictures,
            }
        }

        /// Replaces the thumbnailers with a command line.
        fn makes(&self, line: &str) {
            assert!(self.pictures.makers.set(only("jpg", line)).is_ok());
        }

        fn take(&self, side: i32) -> Option<(i32, i32)> {
            let path = self.photo.as_os_str().as_bytes();
            let picture = self.pictures.take(path, (side, side))?;
            Some((picture.wide, picture.high))
        }

        fn kept(&self, folder: &str) -> PathBuf {
            let name = md5(address(self.photo.as_os_str().as_bytes()).as_bytes());
            self.pictures.folder.join(folder).join(name + ".png")
        }

        /// Puts in the cache one that another program made.
        fn put(&self, folder: &str, (wide, high): (u32, u32), moment: i64) {
            let path = self.kept(folder);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let raw = plain(wide, high, [9, 9, 9, 255]);
            let raw = png::tagged(&raw, &[(MOMENT, &moment.to_string())]);
            fs::write(path, raw).unwrap();
        }

        fn moment(&self) -> i64 {
            fs::metadata(&self.photo).unwrap().mtime()
        }
    }

    impl Drop for Den {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn ready_thumbnail_is_not_made_again() {
        let den = Den::new("pronta");
        den.makes("/usr/bin/false");
        let now = den.moment();
        assert_eq!(den.take(96), None);
        den.put("large", (256, 128), now);
        assert_eq!(den.take(96), Some((96, 48)));
        assert_eq!(den.take(256), Some((256, 128)));
        // Enlarging would give a blurry image.
        assert_eq!(den.take(400), None);
        den.put("large", (200, 100), now);
        assert_eq!(den.take(400), Some((200, 100)));
        // The file changed after it.
        den.put("large", (256, 128), now - 5);
        assert_eq!(den.take(96), None);
    }

    #[test]
    fn thumbnail_made_here_stays_for_everyone() {
        use std::os::unix::fs::PermissionsExt;
        let den = Den::new("feita");
        // The program only exists inside the box, and the image goes to it inside the file itself.
        fs::write(&den.photo, plain(240, 120, [1, 2, 3, 255])).unwrap();
        den.makes("/usr/bin/cp %i %o");
        let Some(made) = den.take(160) else {
            eprintln!("no bubblewrap on this computer, so the test said nothing");
            return;
        };
        assert_eq!(made, (160, 80));
        let raw = fs::read(den.kept("large")).unwrap();
        let moment = den.moment().to_string();
        assert_eq!(png::says(&raw, MOMENT), Some(moment.as_bytes()));
        let own = address(den.photo.as_os_str().as_bytes());
        assert_eq!(png::says(&raw, ADDRESS), Some(own.as_bytes()));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&den.kept("large")), 0o600);
        assert_eq!(mode(den.kept("large").parent().unwrap()), 0o700);
        let beside = fs::read_dir(den.kept("large").parent().unwrap()).unwrap();
        assert_eq!(beside.count(), 1, "a half-written one was left");
    }

    #[test]
    fn only_regular_files_have_thumbnails() {
        let den = Den::new("comum");
        den.makes("/usr/bin/cp %i %o");
        let take = |path: &Path| den.pictures.take(path.as_os_str().as_bytes(), (96, 96));
        assert_eq!(take(&den.folder), None);
        assert_eq!(take(&den.folder.join("sumiu.jpg")), None);
        // A FIFO waits forever for someone to write to it.
        let pipe = den.folder.join("cano.jpg");
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: the path is zero-terminated.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(take(&pipe), None);
        // Those of the cache itself do not generate others.
        den.put("large", (256, 128), 1);
        let own = take(&den.kept("large")).unwrap();
        assert_eq!((own.wide, own.high), (96, 48));
        assert_eq!(fs::read_dir(&den.pictures.folder).unwrap().count(), 1);
    }
}
