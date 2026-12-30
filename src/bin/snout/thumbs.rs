//! As miniaturas da grade.
//!
//! Quem as faz é o Windows, que já guarda num cache as que o Explorer mostrou. Aqui ficam só as da tela e algumas vizinhas: cada uma ocupa de 40 a 260 KB, e guardar todas as que já passaram encheria a memória em uma rolagem.

use crate::icons;
use crate::image::{FROM_CACHE, Image, Picture, THUMBNAIL, square};
use snout::kind::extension;
use snout::memory::give_back;
use snout::protocol::Row;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};

/// Duas dão conta de uma tela sem que duas fotos enormes virem quatro na memória ao mesmo tempo.
const WORKERS: usize = 2;

/// O arquivo e a data dele. Um arquivo salvo de novo é outra imagem.
type Key = (Vec<u8>, u32);

fn key(row: &Row) -> Key {
    (row.path(), row.modified)
}

/// O lado da miniatura e o do ícone de quem não tem uma, em pixels deste monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sides {
    pub picture: i32,
    pub icon: i32,
}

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
/// O que a janela e as threads dividem.
#[derive(Default)]
struct Desk {
    /// O que falta para a tela de agora. A próxima é a do fim.
    wanted: Vec<Key>,
    busy: Vec<Key>,
    done: Vec<(Key, Option<Image>)>,
    /// A janela já foi avisada e ainda não veio buscar.
    is_told: bool,
    is_closed: bool,
}

type Shared = (Mutex<Desk>, Condvar);

struct Slot {
    /// `None` quando o arquivo não tem miniatura.
    image: Option<Image>,
    seen: u64,
}

pub struct Thumbs {
    shared: Arc<Shared>,
    ready: HashMap<Key, Slot>,
    turn: u64,
}

impl Thumbs {
    /// `notify` é chamado de outra thread quando há imagens novas para buscar com [`Thumbs::collect`].
    pub fn start(sides: Sides, notify: impl Fn() + Clone + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        for _ in 0..WORKERS {
            let (shared, notify) = (shared.clone(), notify.clone());
            std::thread::spawn(move || {
                let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
                // SAFETY: o COM é ligado e desligado na mesma thread, e nada dele sobra depois de `work`.
                unsafe {
                    CoInitializeEx(std::ptr::null(), mode);
                    work(&shared, |key| load(key, sides), notify);
                    CoUninitialize();
                }
                drop(shared);
                give_back();
            });
        }
        Self {
            shared,
            ready: HashMap::new(),
            turn: 0,
        }
    }

    pub fn get(&self, row: &Row) -> Option<&Image> {
        self.ready.get(&key(row))?.image.as_ref()
    }

    /// Diz o que está na tela, de cima para baixo. O que falta vai para a fila no lugar do que se esperava antes, e o que saiu há mais tempo é apagado.
    pub fn show<'a>(&mut self, rows: impl Iterator<Item = &'a Row>) {
        self.turn += 1;
        let (mut many, mut missing) = (0, Vec::new());
        // Pasta tem sempre o mesmo desenho.
        for row in rows.filter(|r| !r.is_dir) {
            many += 1;
            let key = key(row);
            match self.ready.get_mut(&key) {
                Some(slot) => slot.seen = self.turn,
                None => missing.push(key),
            }
        }
        let room = many + many / 2;
        if self.ready.len() > room {
            let mut seen: Vec<u64> = self.ready.values().map(|s| s.seen).collect();
            seen.sort_unstable_by(|a, b| b.cmp(a));
            let oldest = seen[room];
            let turn = self.turn;
            self.ready.retain(|_, s| s.seen > oldest || s.seen == turn);
        }
        let (desk, changed) = &*self.shared;
        let mut desk = desk.lock().unwrap();
        missing.retain(|k| !desk.busy.contains(k) && !desk.done.iter().any(|d| d.0 == *k));
        missing.reverse();
        if desk.wanted != missing {
            desk.wanted = missing;
            changed.notify_all();
        }
    }

    /// Busca as que ficaram prontas. Devolve se alguma tem imagem.
    pub fn collect(&mut self) -> bool {
        let done = {
            let mut desk = self.shared.0.lock().unwrap();
            desk.is_told = false;
            std::mem::take(&mut desk.done)
        };
        let has_new = done.iter().any(|d| d.1.is_some());
        let seen = self.turn;
        for (key, image) in done {
            self.ready.insert(key, Slot { image, seen });
        }
        has_new
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        let mut desk = self.shared.0.lock().unwrap();
        desk.is_closed = true;
        self.shared.1.notify_all();
    }
}

fn work(shared: &Shared, load: impl Fn(&Key) -> Option<Image>, notify: impl Fn()) {
    let (desk, changed) = shared;
    let mut now = desk.lock().unwrap();
    while !now.is_closed {
        let Some(key) = now.wanted.pop() else {
            now = changed.wait(now).unwrap();
            continue;
        };
        now.busy.push(key.clone());
        drop(now);
        let image = load(&key);
        now = desk.lock().unwrap();
        now.busy.retain(|k| *k != key);
        now.done.push((key, image));
        if !now.is_told && !now.is_closed {
            now.is_told = true;
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::{Com, painted};
    use std::path::Path;
    use std::time::{Duration, Instant};

    const SIDES: Sides = Sides {
        picture: 96,
        icon: 48,
    };

    fn row(at: u32) -> Row {
        Row {
            name: format!("foto {at}.jpg").into_bytes(),
            folder: b"C:".to_vec(),
            modified: at,
            ..Default::default()
        }
    }

    /// Sem as threads, para o teste decidir quando cada imagem fica pronta.
    fn idle() -> Thumbs {
        Thumbs {
            shared: Arc::default(),
            ready: HashMap::new(),
            turn: 0,
        }
    }

    fn finish_all(thumbs: &mut Thumbs) {
        {
            let mut desk = thumbs.shared.0.lock().unwrap();
            while let Some(key) = desk.wanted.pop() {
                let image = Image::Picture(painted(4, 4, 0xFF00_0000));
                desk.done.push((key, Some(image)));
            }
        }
        thumbs.collect();
    }

    #[test]
    fn guarda_so_o_que_esta_na_tela_e_um_pouco_mais() {
        let mut thumbs = idle();
        for screen in 0..30 {
            let rows: Vec<Row> = (screen * 20..screen * 20 + 20).map(row).collect();
            thumbs.show(rows.iter());
            finish_all(&mut thumbs);
            thumbs.show(rows.iter());
            assert!(thumbs.ready.len() <= 30, "{} guardadas", thumbs.ready.len());
            assert!(rows.iter().all(|r| thumbs.get(r).is_some()), "{screen}");
        }
        thumbs.show(std::iter::empty());
        assert!(thumbs.ready.is_empty());
    }

    #[test]
    fn rolar_troca_a_fila_e_a_de_cima_vem_primeiro() {
        let mut thumbs = idle();
        let rows: Vec<Row> = (0..40).map(row).collect();
        thumbs.show(rows[..20].iter());
        thumbs.shared.0.lock().unwrap().busy.push(key(&rows[25]));
        thumbs.show(rows[20..].iter());
        let desk = thumbs.shared.0.lock().unwrap();
        let next: Vec<Key> = desk.wanted.iter().rev().cloned().collect();
        let wanted = rows[20..].iter().filter(|r| r.modified != 25).map(key);
        assert_eq!(next, wanted.collect::<Vec<_>>());
    }

    #[test]
    fn arquivo_salvo_de_novo_pede_outra_imagem() {
        let mut thumbs = idle();
        let mut one = row(1);
        thumbs.show([&one].into_iter());
        finish_all(&mut thumbs);
        assert!(thumbs.get(&one).is_some());
        one.modified += 1;
        assert!(thumbs.get(&one).is_none());
        // Pasta não entra na fila.
        let folder = Row {
            is_dir: true,
            ..row(2)
        };
        thumbs.show([&one, &folder].into_iter());
        assert_eq!(thumbs.shared.0.lock().unwrap().wanted, [key(&one)]);
    }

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
        let mut thumbs = Thumbs::start(SIDES, move || _ = told.send(()));
        thumbs.show([&photo, &plain, &gone].into_iter());
        let limit = Instant::now() + Duration::from_secs(20);
        while thumbs.ready.len() < 3 && Instant::now() < limit {
            _ = hear.recv_timeout(Duration::from_millis(200));
            thumbs.collect();
        }
        let size = match thumbs.get(&photo) {
            Some(Image::Picture(photo)) => Some((photo.wide, photo.tall)),
            _ => None,
        };
        let none = (thumbs.get(&plain).is_none(), thumbs.get(&gone).is_none());
        let many = thumbs.ready.len();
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
            let name = "thumbs::tests::icones_de_programas_nao_se_acumulam_na_memoria";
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
