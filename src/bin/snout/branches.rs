//! O que há em cada nível da árvore de pastas. Quem lê é a janela, com as permissões da pessoa e fora da thread que desenha, porque um disco dormindo ou um servidor fora do ar demoram a responder.

use snout::pipe::wide;
use snout::text::text;
use std::cmp::Ordering;
use std::fs::{self, DirEntry, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows_sys::Win32::Globalization::{
    CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, LINGUISTIC_IGNORECASE, SORT_DIGITSASNUMBERS,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, QueryDosDeviceW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// Quantas pastas cabem num nível. O resto vira uma linha que diz quantas são, porque ninguém acha nada rolando milhares delas.
pub const MOST: usize = 5000;
/// Até quantas pastas por nível se abre uma a uma para saber se há outras dentro, e quantas entradas se olha em cada. Passou disso, supõe-se que há.
const PEEKS: usize = 300;
const GLANCE: usize = 2000;

/// Uma pasta de um nível da árvore.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Se há outras pastas dentro dela.
    pub opens: bool,
}

/// De onde a árvore começa: um disco ou uma pasta de rede.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    /// Sempre com a barra no fim.
    pub path: String,
    pub label: String,
    pub is_far: bool,
}

/// Se a pasta aparece na árvore. Uma que aponta para outro lugar mostraria as mesmas coisas duas vezes, e as que o Windows esconde de todos são dele.
fn is_shown(about: &Metadata) -> bool {
    let hidden = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    about.is_dir() && !about.is_symlink() && about.file_attributes() & hidden != hidden
}

fn shown(entry: &DirEntry) -> Option<Metadata> {
    // Aqui o Windows já trouxe os atributos junto com o nome, e nada é aberto.
    entry.metadata().ok().filter(is_shown)
}

/// Se há alguma pasta dentro desta.
fn has_folders(path: &Path) -> bool {
    let Ok(inside) = fs::read_dir(path) else {
        return false;
    };
    let mut seen = 0;
    for entry in inside.flatten() {
        seen += 1;
        if seen > GLANCE || shown(&entry).is_some() {
            return true;
        }
    }
    false
}

/// A ordem do Explorer, em que a 2 vem antes da 10.
fn compare(a: &str, b: &str) -> Ordering {
    let (a, b): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
    // SAFETY: os textos têm o tamanho informado. O nome nulo é o do idioma da pessoa.
    let order = unsafe {
        CompareStringEx(
            std::ptr::null(),
            LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS,
            a.as_ptr(),
            a.len() as i32,
            b.as_ptr(),
            b.len() as i32,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    match order {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_GREATER_THAN => Ordering::Greater,
        _ => a.cmp(&b),
    }
}

/// As pastas dentro de `path`, em ordem, e quantas ficaram de fora. Uma pasta que não se pode abrir não tem nenhuma.
pub fn read(path: &str) -> (Vec<Branch>, usize) {
    let Ok(inside) = fs::read_dir(path) else {
        return (Vec::new(), 0);
    };
    let mut all: Vec<(String, u32)> = inside
        .flatten()
        .filter_map(|entry| {
            let about = shown(&entry)?;
            Some((
                entry.file_name().into_string().ok()?,
                about.file_attributes(),
            ))
        })
        .collect();
    all.sort_by(|a, b| compare(&a.0, &b.0));
    let left = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    // Num servidor cada pergunta é uma viagem, e abrir uma pasta que está só na nuvem poderia buscá-la.
    let is_costly = path.starts_with(r"\\") || all.len() > PEEKS;
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    let branches = all.into_iter().map(|(name, attributes)| Branch {
        opens: is_costly || attributes & away != 0 || has_folders(&Path::new(path).join(&name)),
        name,
    });
    (branches.collect(), left)
}

/// O nome que a pessoa deu ao disco. `None` se não há disco ali, como num leitor de cartão vazio.
fn volume_name(root: &str) -> Option<String> {
    let mut name = [0u16; 64];
    // SAFETY: o caminho termina em zero, e o tamanho informado é o do buffer. O resto não interessa e vai nulo.
    let ok = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    let len = name.iter().position(|unit| *unit == 0)?;
    (ok != 0).then(|| String::from_utf16_lossy(&name[..len]))
}

/// Uma letra criada com `subst` é só outro nome de uma pasta, e o serviço não a conhece.
fn is_alias(letter: char) -> bool {
    let mut target = [0u16; 300];
    // SAFETY: o nome termina em zero, e o tamanho informado é o do buffer.
    let len = unsafe {
        let name = wide(&format!("{letter}:"));
        QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32)
    };
    len > 0 && target.starts_with(&br"\??\".map(u16::from))
}

/// Os discos que o serviço indexa e as pastas de rede que a pessoa incluiu.
pub fn roots(network: &[String]) -> Vec<Root> {
    // SAFETY: a chamada não recebe nada.
    let letters = unsafe { GetLogicalDrives() };
    let disks = ('A'..='Z').enumerate().filter_map(|(at, letter)| {
        let path = format!("{letter}:\\");
        // SAFETY: o caminho termina em zero.
        let is_disk = letters >> at & 1 == 1
            && [DRIVE_FIXED, DRIVE_REMOVABLE]
                .contains(&unsafe { GetDriveTypeW(wide(&path).as_ptr()) })
            && !is_alias(letter);
        let name = is_disk.then(|| volume_name(&path))??;
        let name = if name.is_empty() { text().disk } else { &name };
        Some(Root {
            label: format!("{name} ({letter}:)"),
            path,
            is_far: false,
        })
    });
    let far = network.iter().map(|folder| {
        let folder = folder.trim_end_matches('\\');
        Root {
            path: format!("{folder}\\"),
            label: folder.to_owned(),
            is_far: true,
        }
    });
    disks.chain(far).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(what: &str) -> Self {
            let name = format!("snout-ramos-{what}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn folder(&self, name: &str) {
            fs::create_dir_all(self.0.join(name)).unwrap();
        }

        fn read(&self) -> (Vec<Branch>, usize) {
            read(&format!("{}\\", self.0.display()))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nivel_traz_so_as_pastas_na_ordem_do_explorer() {
        let temp = Temp::new("ordem");
        for name in ["foto 10", "Foto 2", "árvore", "Zebra", r"cheia\dentro"] {
            temp.folder(name);
        }
        fs::write(temp.0.join("arquivo.txt"), "x").unwrap();
        fs::write(temp.0.join(r"Zebra\so-arquivo.txt"), "x").unwrap();
        let (all, left) = temp.read();
        let names: Vec<&str> = all.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["árvore", "cheia", "Foto 2", "foto 10", "Zebra"]);
        assert_eq!(left, 0);
        let opens: Vec<&str> = all
            .iter()
            .filter(|b| b.opens)
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(opens, ["cheia"]);
    }

    #[test]
    fn atalho_de_pasta_e_pasta_do_sistema_ficam_de_fora() {
        let temp = Temp::new("escondidas");
        for name in ["comum", "escondida", "sistema"] {
            temp.folder(name);
        }
        let run = |args: &[&str]| {
            let mut line = Command::new("cmd");
            line.arg("/c").args(args).current_dir(&temp.0);
            assert!(line.output().unwrap().status.success(), "{args:?}");
        };
        run(&["mklink", "/J", "outra", "comum"]);
        run(&["attrib", "+h", "escondida"]);
        run(&["attrib", "+h", "+s", "sistema"]);
        let names: Vec<String> = temp.read().0.into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["comum", "escondida"]);
    }

    #[test]
    fn pasta_que_nao_existe_nao_tem_nada_dentro() {
        assert_eq!(read(r"C:\esta-pasta-nao-existe-mesmo\"), (Vec::new(), 0));
    }

    #[test]
    fn discos_e_pastas_de_rede_sao_o_comeco_de_tudo() {
        let all = roots(&[r"\\nas\fotos".into(), r"\\nas\videos\".into()]);
        let system = all.iter().find(|root| root.path == r"C:\").unwrap();
        assert!(system.label.ends_with(" (C:)") && !system.is_far);
        let far: Vec<(&str, &str)> = all
            .iter()
            .filter(|root| root.is_far)
            .map(|root| (root.path.as_str(), root.label.as_str()))
            .collect();
        assert_eq!(
            far,
            [
                (r"\\nas\fotos\", r"\\nas\fotos"),
                (r"\\nas\videos\", r"\\nas\videos")
            ]
        );
    }
}
