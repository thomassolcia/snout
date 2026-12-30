//! As miniaturas da grade que o Windows faz. Ele já guarda num cache as que o Explorer mostrou.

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

/// Se abrir um arquivo com estes atributos faria o Windows baixá-lo.
pub fn is_away(attributes: u32) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & away != 0
}

/// A imagem de um arquivo, ou `None` se ele não tiver uma. Pode demorar.
fn load(row: &Key, sides: Sides) -> Option<Image> {
    let path = crate::actions::with_zero(&row.0);
    // SAFETY: o caminho termina em zero.
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    // Um arquivo que está só na nuvem não é aberto: rolar a lista não pode baixar uma pasta inteira.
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

/// Faz o trabalho de uma thread com o COM ligado, e devolve a memória que ele deixar.
pub fn with_com(work: &mut dyn FnMut()) {
    let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
    // SAFETY: o COM é ligado e desligado na mesma thread, e nada dele sobra depois de `work`.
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

    /// Uma imagem de verdade, para a miniatura vir do Windows e não de um dublê.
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
    fn miniatura_vem_do_windows_na_proporcao_do_arquivo() {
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

    /// O Explorer guarda dentro do programa cada ícone que faz para ele, e nunca solta. Uma pasta cheia de atalhos levava a janela de 5 para 30 MB.
    #[test]
    fn icones_de_programas_nao_se_acumulam_na_memoria() {
        // Os outros testes também gastam memória, então a conta é feita num processo à parte.
        const ALONE: &str = "SNOUT_SOZINHO";
        if std::env::var_os(ALONE).is_none() {
            let name = "explorer::tests::icones_de_programas_nao_se_acumulam_na_memoria";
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
        // Só uns 70 deles trazem um ícone.
        assert!(many > 30, "só {many} com ícone");
        assert!(grown < 4_000_000, "{grown} bytes a mais");
    }
}
