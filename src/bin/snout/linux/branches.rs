//! O que há em cada nível da árvore de pastas no Linux. Quem lê é a janela, com as permissões da pessoa e fora da thread que desenha, porque um disco dormindo demora a responder.

use crate::branches::{Branch, GLANCE, MOST, PEEKS};
use snout::fold::folded;
use snout::linux::mounts::{Mounts, is_within};
use snout::text::text;
use std::cmp::Ordering;
use std::fs::{self, DirEntry};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// De onde a árvore começa.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    /// Sempre com a barra no fim.
    pub path: String,
    pub label: String,
    pub is_home: bool,
}

/// As pastas do próprio sistema. Um disco montado numa delas é parte dele, e aparece descendo pela raiz.
const SYSTEM: [&str; 14] = [
    "boot", "efi", "etc", "home", "nix", "opt", "ostree", "root", "snap", "srv", "sysroot", "tmp",
    "usr", "var",
];

fn mounts() -> Mounts {
    Mounts::read(&fs::read("/proc/self/mountinfo").unwrap_or_default())
}

/// O nome da pasta, se ela aparece na árvore. Um atalho mostraria as mesmas coisas duas vezes, e um nome com aspas não teria como ser escrito na busca.
fn folder_name(entry: &DirEntry) -> Option<String> {
    let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
    let name = is_folder.then(|| entry.file_name().into_string().ok())??;
    (!name.contains('"')).then_some(name)
}

/// Se há alguma pasta dentro desta.
fn has_folders(path: &Path) -> bool {
    let Ok(inside) = fs::read_dir(path) else {
        return false;
    };
    let mut seen = 0;
    inside.flatten().any(|entry| {
        seen += 1;
        seen > GLANCE || folder_name(&entry).is_some()
    })
}

/// Um número do começo deste texto, sem os zeros à esquerda, e onde ele acaba.
fn number(text: &[u8]) -> (&[u8], usize) {
    let end = text.iter().position(|b| !b.is_ascii_digit());
    let end = end.unwrap_or(text.len());
    let zeros = text[..end].iter().take_while(|b| **b == b'0').count();
    (&text[zeros..end], end)
}

/// A ordem dos gerenciadores de arquivos, em que a 2 vem antes da 10.
fn natural(mut a: &[u8], mut b: &[u8]) -> Ordering {
    loop {
        let (Some(x), Some(y)) = (a.first(), b.first()) else {
            return a.len().cmp(&b.len());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let ((one, end), (other, stop)) = (number(a), number(b));
            let order = one.len().cmp(&other.len()).then_with(|| one.cmp(other));
            if order.is_ne() {
                return order;
            }
            (a, b) = (&a[end..], &b[stop..]);
        } else if x != y {
            return x.cmp(y);
        } else {
            (a, b) = (&a[1..], &b[1..]);
        }
    }
}

/// As pastas dentro de `path`, em ordem, e quantas ficaram de fora. As que começam com um ponto são de programas, e vêm depois das da pessoa. Uma pasta que não se pode abrir não tem nenhuma.
pub fn read(path: &str) -> (Vec<Branch>, usize) {
    read_in(path, &mounts())
}

fn read_in(path: &str, mounts: &Mounts) -> (Vec<Branch>, usize) {
    let Ok(inside) = fs::read_dir(path) else {
        return (Vec::new(), 0);
    };
    let inside = inside.flatten().filter_map(|entry| {
        let name = folder_name(&entry)?;
        // O que não está na busca, como `/proc` e as pastas de rede, só levaria a uma lista vazia.
        let is_out = mounts.is_shut(entry.path().as_os_str().as_bytes());
        (!is_out).then(|| (name.starts_with('.'), folded(name.as_bytes()), name))
    });
    let mut all: Vec<(bool, Vec<u8>, String)> = inside.collect();
    all.sort_by(|a, b| {
        let by_name = || natural(&a.1, &b.1).then_with(|| a.2.cmp(&b.2));
        a.0.cmp(&b.0).then_with(by_name)
    });
    let left = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    let is_costly = all.len() > PEEKS;
    let branches = all.into_iter().map(|(_, _, name)| Branch {
        opens: is_costly || has_folders(&Path::new(path).join(&name)),
        name,
    });
    (branches.collect(), left)
}

/// A pasta da pessoa, a raiz e os discos montados fora das pastas do sistema, como os pendrives.
pub fn roots() -> Vec<Root> {
    let home = std::env::var("HOME").ok();
    // Na busca nenhum caminho passa por um atalho.
    let home = home.and_then(|home| {
        fs::canonicalize(home)
            .ok()?
            .into_os_string()
            .into_string()
            .ok()
    });
    roots_in(home.as_deref(), &mounts())
}

fn roots_in(home: Option<&str>, mounts: &Mounts) -> Vec<Root> {
    let t = text();
    let home = home.filter(|home| *home != "/").map(|home| Root {
        path: format!("{home}/"),
        label: t.home_folder.to_owned(),
        is_home: true,
    });
    let system = Root {
        path: "/".to_owned(),
        label: t.file_system.to_owned(),
        is_home: false,
    };
    let is_own = |point: &str| {
        let first = point.split('/').nth(1).unwrap_or_default();
        let is_run = first == "run" && !is_within(point.as_bytes(), b"/run/media");
        !is_run && !SYSTEM.contains(&first)
    };
    let disks = mounts.used.iter().filter_map(|mount| {
        let point = std::str::from_utf8(&mount.point).ok()?;
        let name = point.rsplit('/').next().filter(|name| !name.is_empty())?;
        is_own(point).then(|| Root {
            path: format!("{point}/"),
            label: name.to_owned(),
            is_home: false,
        })
    });
    home.into_iter().chain([system]).chain(disks).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    struct Temp(PathBuf);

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
            read_in(&format!("{}/", self.0.display()), &Mounts::default())
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nivel_traz_so_as_pastas_em_ordem_e_as_ocultas_no_fim() {
        let temp = Temp::new("ordem");
        for name in [
            "foto 10",
            "Foto 2",
            "foto 02",
            "árvore",
            ".config",
            "Zebra",
            "cheia/dentro",
            "com \"aspas\"",
        ] {
            temp.folder(name);
        }
        fs::write(temp.0.join("arquivo.txt"), "x").unwrap();
        fs::write(temp.0.join("Zebra/so-arquivo.txt"), "x").unwrap();
        symlink("cheia", temp.0.join("atalho")).unwrap();
        let (all, left) = temp.read();
        let names: Vec<&str> = all.iter().map(|b| b.name.as_str()).collect();
        let order = [
            "árvore", "cheia", "Foto 2", "foto 02", "foto 10", "Zebra", ".config",
        ];
        assert_eq!((names, left), (order.to_vec(), 0));
        let opens = all.iter().filter(|b| b.opens).map(|b| b.name.as_str());
        assert_eq!(opens.collect::<Vec<_>>(), ["cheia"]);
        assert_eq!(read("/esta-pasta-nao-existe-mesmo/"), (Vec::new(), 0));
    }

    #[test]
    fn arvore_comeca_na_pessoa_na_raiz_e_nos_discos_dela() {
        let text = "\
24 1 8:2 / / rw - ext4 /dev/sda2 rw
27 24 0:25 / /run rw - tmpfs tmpfs rw
28 24 0:22 / /proc rw - proc proc rw
29 24 8:1 / /boot/efi rw - vfat /dev/sda1 rw
30 24 8:5 / /home rw - ext4 /dev/sda5 rw
31 24 8:17 / /dados rw - ext4 /dev/sdb1 rw
32 27 8:33 / /run/media/ana/PEN rw - exfat /dev/sdc1 rw
33 24 0:50 / /mnt/servidor rw - nfs4 nas:/ rw
";
        let mounts = Mounts::read(text.as_bytes());
        let all = roots_in(Some("/home/ana"), &mounts);
        let paths: Vec<&str> = all.iter().map(|root| root.path.as_str()).collect();
        assert_eq!(paths, ["/home/ana/", "/", "/dados/", "/run/media/ana/PEN/"]);
        assert_eq!((all[0].is_home, all[1].is_home), (true, false));
        assert_eq!((&*all[2].label, &*all[3].label), ("dados", "PEN"));
        assert_eq!(roots_in(Some("/"), &mounts).len(), 3);
    }

    /// Neste computador mesmo: a raiz não mostra o que o sistema inventa na hora.
    #[test]
    fn raiz_nao_mostra_o_que_nao_esta_na_busca() {
        let (all, _) = read("/");
        let has = |name: &str| all.iter().any(|branch| branch.name == name);
        assert!(has("usr") && !has("proc") && !has("sys"));
        assert!(roots().iter().any(|root| root.path == "/"));
    }
}
