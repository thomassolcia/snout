//! O que a janela pede ao sistema e o que ela ouve dele, igual no Wayland e no X11. Quem cuida de cada um está em `wayland.rs` e em `x11.rs`.

use super::canvas::Area;
use super::carry::Reply;
use super::outside::{Report, Swap};
use super::trash::Outcome;
use std::ffi::OsString;
use std::io;
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Uma das nossas janelas: a principal é a zero, e os menus abertos vêm depois, na ordem em que um abriu o outro.
pub type Layer = usize;

/// As bordas da janela, uma em cada bit, na conta do Wayland.
pub mod edge {
    pub const TOP: u32 = 1;
    pub const BELOW: u32 = 2;
    pub const LEFT: u32 = 4;
    pub const RIGHT: u32 = 8;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    Arrow,
    Text,
    /// Em cima do que abre com um clique só.
    Hand,
    /// Entre duas colunas.
    Column,
    Edge(u32),
}

/// O que só o gerenciador de janelas sabe fazer com a nossa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    Move,
    Edge(u32),
    Least,
    Most,
    /// De volta ao tamanho de antes.
    Back,
    /// A tela inteira, sem moldura nenhuma, e a volta dela.
    Fill,
    Unfill,
    /// Fica na frente das outras, ou deixa de ficar.
    Top(bool),
    /// O menu que toda janela tem, neste lugar dela.
    Menu(i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// De onde um menu sai.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// Embaixo de `Area`, a partir da esquerda dela.
    Below,
    /// Embaixo, acabando na direita dela.
    BelowRight,
    /// Ao lado, para um menu que sai da linha de outro.
    Beside,
}

/// O desenho do teclado.
#[derive(Debug)]
pub enum Board {
    File(OwnedFd, u32),
    /// As regras, o modelo, o idioma, a variante e as opções, para quem só sabe os nomes.
    Names([String; 5]),
}

/// O que vai para a área de transferência. Quem cola escolhe a forma que entende.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub text: String,
    /// Os caminhos dos arquivos, vazio quando só há texto.
    pub files: Vec<Vec<u8>>,
    pub is_cut: bool,
}

/// Quanto o que se leva com o mouse fica longe da ponta da seta, sem contar a ampliação.
pub const ASIDE: i32 = 14;

/// O desenho que acompanha a seta do mouse enquanto se leva um arquivo, já na ampliação da tela.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub dots: Vec<u32>,
    pub size: (i32, i32),
}

#[derive(Debug)]
pub enum News {
    /// Uma janela passou a ter este tamanho, sem contar a ampliação da tela.
    Size(Layer, i32, i32),
    /// Quanto a tela amplia, em 120 avos.
    Zoom(u32),
    /// Se quem desenha a moldura é o sistema.
    Framed(bool),
    State {
        is_active: bool,
        is_wide: bool,
        is_full: bool,
    },
    /// Se a janela fica na frente das outras. Só diz isso o sistema em que um programa pode pedir.
    Top(bool),
    Close,
    /// A janela foi minimizada. No Wayland o programa não fica sabendo.
    Least,
    /// O que está na tela se perdeu, e precisa ser desenhado de novo.
    Lost(Layer),
    /// O mouse está nesta janela, sem contar a ampliação.
    Point(Layer, f32, f32),
    Leave,
    Press(Button),
    Release(Button),
    /// Quantas linhas a roda andou.
    Wheel(f32),
    Board(Board),
    Hold([u32; 4]),
    /// Quantas vezes por segundo uma tecla segurada se repete, e depois de quanto tempo. Zero quando é o sistema quem repete.
    Pace(u32, u32),
    Key {
        key: u32,
        is_down: bool,
    },
    /// As teclas passaram a ir para outra janela.
    Unheard,
    /// O programa chamado para abrir isto disse que não deu.
    Unopened(String),
    /// Os itens que a pessoa mandou excluir já foram, ou não deu.
    Away(Outcome),
    /// O que se copia ou move andou mais um pouco, e no fim como foi.
    Carrying,
    Carried(Reply),
    /// Os nomes de vários itens mudaram, ou não.
    Renamed(super::names::Reply),
    /// A lista está no arquivo, ou não deu.
    Exported(Result<usize, crate::export::Trouble>),
    /// O que mudou por último, para a pergunta deste número, ou nada se ninguém respondeu.
    Latest(u64, Option<Vec<snout::changes::News>>),
    /// Como os discos estão, ou nada se o serviço não respondeu, e como acabou o que se pediu ao administrador.
    Drives(Option<Vec<crate::drives::Drive>>),
    Altered(super::drives::Ended),
    /// O que ficou valendo na busca pelo navegador, ou por que não deu, e a porta pedida.
    Served(u16, io::Result<snout::web::Config>),
    /// O que deu a troca do ícone ou da tecla que abre o Snout.
    Outside(Swap, Report),
    /// Ficaram prontas miniaturas da grade, ou o arquivo do painel.
    Pictured,
    /// O que há num nível da árvore de pastas.
    Folders(super::window::Arrival),
    /// Quantas linhas a roda ou o touchpad andou para o lado.
    Slide(f32),
    /// O sistema fechou os menus.
    Dismissed,
    Pasted(String),
}

/// Por onde as outras threads mandam notícias, com uma campainha para acordar a janela.
#[derive(Clone)]
pub struct Post {
    out: Sender<News>,
    bell: RawFd,
}

impl Post {
    pub fn new() -> io::Result<(Self, Receiver<News>)> {
        // SAFETY: a chamada só recebe números, e a campainha dura até o fim do programa.
        let bell = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if bell < 0 {
            return Err(io::Error::last_os_error());
        }
        let (out, news) = channel();
        Ok((Self { out, bell }, news))
    }

    pub fn bell(&self) -> RawFd {
        self.bell
    }

    pub fn ring(&self) {
        let one = 1u64;
        // SAFETY: a campainha recebe oito bytes.
        unsafe { libc::write(self.bell, (&raw const one).cast(), 8) };
    }

    pub fn hush(&self) {
        let mut value = 0u64;
        // SAFETY: a campainha sempre entrega oito bytes.
        unsafe { libc::read(self.bell, (&raw mut value).cast(), 8) };
    }

    pub fn send(&self, news: News) {
        _ = self.out.send(news);
        self.ring();
    }
}

pub trait Screen {
    fn fd(&self) -> RawFd;
    fn flush(&mut self) -> io::Result<()>;
    /// Lê o que já chegou. Pode não haver nada de novo.
    fn read(&mut self, news: &mut Vec<News>) -> io::Result<()>;
    /// Uma folha de `size` pontos para desenhar, ou nada se ainda não é hora. `is_clear` pede uma que deixa ver o que está atrás, e volta `false` se o sistema não tem isso.
    fn sheet(
        &mut self,
        layer: Layer,
        size: (i32, i32),
        is_clear: &mut bool,
    ) -> io::Result<Option<&mut [u32]>>;
    fn show(&mut self, layer: Layer) -> io::Result<()>;
    fn title(&mut self, title: &str);
    fn cursor(&mut self, cursor: Cursor);
    fn act(&mut self, deed: Deed);
    /// Abre um menu com este tamanho, sem contar a ampliação, preso a uma área da janela mais de cima. Ele pode sair menor, se não couber na tela.
    fn open(&mut self, from: Area, side: Side, size: (i32, i32));
    /// Fecha os menus até sobrarem `left`.
    fn close(&mut self, left: usize);
    fn copy(&mut self, clip: Clip);
    /// Leva isto junto com o mouse, que está com o botão apertado, até o programa em que ele for solto.
    fn drag(&mut self, clip: Clip, tag: Tag);
    /// Pede o texto da área de transferência, que chega depois como notícia.
    fn paste(&mut self);
    /// Se o que copiamos ainda está valendo. Sem o programa aberto ele se perde.
    fn is_owner(&self) -> bool;
    /// Tira a janela da tela sem sair do programa. Quem a traz de volta é `rise`, com o tamanho `size`, que é o de quando ela não ocupa a tela inteira.
    fn vanish(&mut self, size: (i32, i32));
    /// Põe a janela na frente das outras. O `token` é a senha do ambiente para isso, que nem todos dão.
    fn rise(&mut self, token: Option<String>) -> io::Result<()>;
    /// Se já há notícias lidas esperando, e então não é hora de dormir.
    fn is_waiting(&self) -> bool {
        false
    }
}

/// As formas em que o mesmo conteúdo é oferecido, da mais completa para a mais simples.
pub mod form {
    pub const FILES: &str = "text/uri-list";
    /// O que o gerenciador de arquivos do GNOME, o do Cinnamon e o do Xfce esperam.
    pub const GNOME: &str = "x-special/gnome-copied-files";
    /// Diz ao do KDE que é para mover.
    pub const CUT: &str = "application/x-kde-cutselection";
    pub const TEXTS: [&str; 5] = [
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "TEXT",
        "STRING",
    ];
}

impl Clip {
    pub fn forms(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !self.files.is_empty() {
            out.extend([form::FILES, form::GNOME]);
            if self.is_cut {
                out.push(form::CUT);
            }
        }
        out.extend(form::TEXTS);
        out
    }

    pub fn data(&self, wanted: &str) -> Option<Vec<u8>> {
        let links = || self.files.iter().map(|path| link(path));
        Some(match wanted {
            form::FILES => links().map(|link| link + "\r\n").collect::<String>().into(),
            form::GNOME => {
                let what = if self.is_cut { "cut" } else { "copy" };
                let lines: Vec<String> = [what.to_owned()].into_iter().chain(links()).collect();
                lines.join("\n").into()
            }
            form::CUT => vec![b'0' + u8::from(self.is_cut)],
            _ if form::TEXTS.contains(&wanted) => self.text.clone().into(),
            _ => return None,
        })
    }
}

/// O endereço de um arquivo.
pub fn link(path: &[u8]) -> String {
    format!("file://{}", escaped(path))
}

/// O caminho de um endereço `file://`, de volta aos bytes que ele tem no disco.
pub fn path_in(link: &str) -> Option<PathBuf> {
    let link = link.strip_prefix("file://")?;
    // Entre as barras pode vir o nome do próprio computador.
    let mut rest = link.as_bytes().get(link.find('/')?..)?;
    let mut path = Vec::with_capacity(rest.len());
    while let [byte, tail @ ..] = rest {
        rest = tail;
        if *byte != b'%' {
            path.push(*byte);
            continue;
        }
        let (code, tail) = rest.split_at_checked(2)?;
        path.push(u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok()?);
        rest = tail;
    }
    Some(PathBuf::from(OsString::from_vec(path)))
}

/// Um caminho com o que não é letra, número ou sinal simples escrito em hexadecimal.
pub fn escaped(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(*byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arquivos_saem_no_jeito_que_cada_programa_entende() {
        let clip = Clip {
            text: "/a/b c.txt\n/ç".to_owned(),
            files: vec![b"/a/b c.txt".to_vec(), "/ç".as_bytes().to_vec()],
            is_cut: false,
        };
        let data = |clip: &Clip, form: &str| String::from_utf8(clip.data(form).unwrap()).unwrap();
        assert_eq!(
            data(&clip, form::FILES),
            "file:///a/b%20c.txt\r\nfile:///%C3%A7\r\n"
        );
        assert_eq!(
            data(&clip, form::GNOME),
            "copy\nfile:///a/b%20c.txt\nfile:///%C3%A7"
        );
        assert_eq!(data(&clip, "text/plain"), clip.text);
        assert_eq!(clip.data("image/png"), None);
        assert!(!clip.forms().contains(&form::CUT));
        let cut = Clip {
            is_cut: true,
            ..clip
        };
        assert_eq!(data(&cut, form::GNOME).lines().next(), Some("cut"));
        assert_eq!(data(&cut, form::CUT), "1");
        for form in cut.forms() {
            assert!(cut.data(form).is_some(), "{form}");
        }
    }

    #[test]
    fn so_texto_nao_oferece_arquivo() {
        let clip = Clip {
            text: "oi".to_owned(),
            ..Clip::default()
        };
        assert_eq!(clip.forms(), form::TEXTS);
    }

    /// Um nome que não é texto continua levando ao mesmo arquivo.
    #[test]
    fn endereco_guarda_todos_os_bytes() {
        assert_eq!(link(b"/a%\xFF#?"), "file:///a%25%FF%23%3F");
        for path in [&b"/a%\xFF#?"[..], "/ç é/x".as_bytes()] {
            let back = path_in(&link(path)).unwrap();
            assert_eq!(back.into_os_string().into_vec(), path);
        }
        assert_eq!(path_in("file://ana/x"), Some("/x".into()));
        for wrong in ["/x", "http://a/x", "file://", "file:///%", "file:///%G0"] {
            assert_eq!(path_in(wrong), None, "{wrong}");
        }
    }
}
