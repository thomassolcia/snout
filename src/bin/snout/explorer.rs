//! The grid thumbnails that Windows makes. It already keeps in a cache the ones Explorer has shown.

use crate::cells::Sides;
use crate::icons;
use crate::image::{FROM_CACHE, Image, Picture, THUMBNAIL, square};
use crate::thumbs::{Key, Thumbs};
use snout::kind::extension;
use snout::memory::give_back;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};

/// Whether opening a file with these attributes would make Windows download it.
pub fn is_away(attributes: u32) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & away != 0
}

/// The image of a file, or `None` if it has none. It may take a while.
fn load(row: &Key, sides: Sides) -> Option<Image> {
    let path = crate::actions::with_zero(&row.0);
    // SAFETY: the path is zero-terminated.
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    // A file that exists only in the cloud is not opened: scrolling the list must not download a whole folder.
    let is_away = is_away(attributes);
    let ending = extension(&row.0).to_ascii_lowercase();
    if icons::is_own(&ending) {
        let icon = (!is_away).then(|| icons::of_file(&path, &ending, sides.icon));
        return icon.flatten();
    }
    let how = if is_away {
        THUMBNAIL | FROM_CACHE
    } else {
        THUMBNAIL
    };
    let picture = Picture::of_file(&path, square(sides.picture), how);
    picture.ok().map(Image::Picture)
}

/// Does a thread's work with COM initialized, and gives back the memory it leaves behind.
pub fn with_com(work: &mut dyn FnMut()) {
    let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
    // SAFETY: COM is initialized and uninitialized on the same thread, and nothing of it is left after `work`.
    unsafe {
        CoInitializeEx(std::ptr::null(), mode);
        work();
        CoUninitialize();
    }
    give_back();
}

pub fn start(sides: Sides, notify: impl Fn() + Clone + Send + 'static) -> Thumbs<Image> {
    Thumbs::start(move |key| load(key, sides), with_com, notify)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::Com;
    use snout::protocol::Row;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const SIDES: Sides = Sides {
        picture: 96,
        icon: 48,
    };

    /// A real picture, so the thumbnail comes from Windows and not from a stand-in.
    fn write_picture(folder: &Path, name: &str, wide: u32, tall: u32) -> Row {
        let mut raw = b"BM".to_vec();
        let points = wide * tall * 4;
        for n in [54 + points, 0, 54, 40, wide, tall, 32 << 16 | 1, 0, points] {
            raw.extend(n.to_le_bytes());
        }
        raw.extend([0; 16]);
        raw.extend((0..wide * tall).flat_map(|_| 0xFF20_80F0_u32.to_le_bytes()));
        let path = folder.join(name);
        std::fs::write(&path, raw).unwrap();
        Row {
            name: name.into(),
            folder: folder.to_str().unwrap().into(),
            ..Default::default()
        }
    }

    #[test]
    fn thumbnail_comes_from_windows_in_the_file_proportions() {
        let folder = std::env::temp_dir().join(format!("snout-miniaturas-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let photo = write_picture(&folder, "larga.bmp", 400, 200);
        let plain = Row {
            name: b"nota.qualquercoisa".to_vec(),
            ..photo.clone()
        };
        std::fs::write(folder.join("nota.qualquercoisa"), "oi").unwrap();
        let gone = Row {
            name: b"sumiu.bmp".to_vec(),
            ..photo.clone()
        };
        let (told, hear) = std::sync::mpsc::channel();
        let mut thumbs = start(SIDES, move || _ = told.send(()));
        thumbs.show([&photo, &plain, &gone].into_iter());
        let limit = Instant::now() + Duration::from_secs(20);
        while thumbs.known() < 3 && Instant::now() < limit {
            _ = hear.recv_timeout(Duration::from_millis(200));
            thumbs.collect();
        }
        let size = match thumbs.get(&photo) {
            Some(Image::Picture(photo)) => Some((photo.wide, photo.tall)),
            _ => None,
        };
        let none = (thumbs.get(&plain).is_none(), thumbs.get(&gone).is_none());
        let many = thumbs.known();
        drop(thumbs);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(size, Some((96, 48)));
        assert_eq!((none, many), ((true, true), 3));
    }

    /// Explorer keeps inside the program every icon it makes for it, and never lets go. A folder full of shortcuts took the window from 5 to 30 MB.
    #[test]
    fn program_icons_do_not_pile_up_in_memory() {
        // The other tests also use memory, so the measuring is done in a separate process.
        const ALONE: &str = "SNOUT_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = "explorer::tests::program_icons_do_not_pile_up_in_memory";
            let test = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(ALONE, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&test.stdout);
            assert!(test.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let _com = Com::start();
        let folder = std::env::var("SystemRoot").unwrap() + "\\System32";
        let programs = std::fs::read_dir(&folder).unwrap().filter_map(|f| {
            let name = f.ok()?.file_name().into_string().ok()?;
            name.ends_with(".exe").then(|| format!("{folder}\\{name}"))
        });
        let sides = Sides {
            picture: 256,
            icon: 128,
        };
        let (mut many, mut before) = (0, 0);
        for (at, path) in programs.take(260).enumerate() {
            if at == 20 {
                give_back();
                before = snout::memory::usage().PrivateUsage;
            }
            many += load(&(path.into_bytes(), 0), sides).is_some() as u32;
        }
        give_back();
        let grown = snout::memory::usage().PrivateUsage.saturating_sub(before);
        // Only about 70 of them carry an icon.
        assert!(many > 30, "only {many} with an icon");
        assert!(grown < 4_000_000, "{grown} bytes more");
    }
}
