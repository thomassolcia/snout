//! O que um arquivo diz de si mesmo: a largura de uma foto, o artista de uma música, as páginas de um documento. E as somas de verificação, que dizem se dois arquivos são iguais por dentro.
//!
//! No Windows quem lê é o sistema de propriedades dele, o mesmo das colunas do Explorer. Ele chama os leitores que cada programa instalou, então isto só roda num processo preso, que pode cair. No Linux quem lê é [`crate::media`], no mesmo processo à parte. Uma propriedade é pedida pelo nome que ela tem no Windows, como `System.Image.HorizontalSize`, e as que são daqui começam por `Snout.`.

#[cfg(any(unix, test))]
pub(crate) mod hash;
#[cfg(unix)]
#[path = "linux/labels.rs"]
pub mod labels;
mod sums;
#[cfg(windows)]
mod system;
#[cfg(unix)]
#[path = "linux/property.rs"]
mod system;

pub use self::system::read;
#[cfg(windows)]
pub use self::system::{all, label};
use crate::fold::{cmp_names, folded};
use crate::kind::{Kind, extension};
use crate::protocol::{Reader, put_text};
use crate::runs::Run;
use crate::search::Order;
use crate::text::Text;
use std::cmp::Ordering;

pub const WIDTH: &str = "Snout.Width";
pub const HEIGHT: &str = "Snout.Height";
pub const DIMENSIONS: &str = "Snout.Dimensions";
pub const BITRATE: &str = "Snout.Bitrate";
pub const CRC32: &str = "Snout.CRC32";
pub const MD5: &str = "Snout.MD5";
pub const SHA1: &str = "Snout.SHA1";
pub const SHA256: &str = "Snout.SHA256";

/// Quantas vezes o item foi aberto pelo Snout e quando foi a última. Quem sabe é [`crate::runs`], e não o arquivo.
pub const RUNS: &str = "Snout.Runs";
pub const LAST_RUN: &str = "Snout.LastRun";

/// As que são daqui, na ordem dos nomes delas em [`Text::own_fields`].
pub const OWN: [&str; 10] = [
    RUNS, LAST_RUN, WIDTH, HEIGHT, DIMENSIONS, BITRATE, CRC32, MD5, SHA1, SHA256,
];

/// As que o índice já responde, com a ordem de cada uma. Ler de novo em cada arquivo daria o mesmo valor, bem mais devagar, e duas colunas iguais.
const IN_INDEX: [(&str, Order); 9] = [
    ("System.ItemNameDisplay", Order::Name),
    ("System.FileName", Order::Name),
    ("System.ItemFolderPathDisplay", Order::Path),
    ("System.ItemTypeText", Order::Kind),
    ("System.Size", Order::Size),
    ("System.DateModified", Order::Modified),
    ("System.DateCreated", Order::Created),
    ("System.DateAccessed", Order::Accessed),
    ("System.FileAttributes", Order::Attributes),
];

/// A ordem do índice que vale por esta propriedade, se houver uma.
pub fn in_index(field: &str) -> Option<Order> {
    let mut all = IN_INDEX.iter();
    all.find(|known| known.0.eq_ignore_ascii_case(field))
        .map(|known| known.1)
}

/// O maior nome de propriedade que alguém pode pedir, e quantas de uma vez.
pub const LONGEST: usize = 200;
pub const MOST: usize = 40;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    /// O arquivo não tem essa propriedade.
    #[default]
    None,
    Number(f64),
    /// Em segundos desde 1970, como as datas do índice.
    Date(u64),
    Text(String),
}

impl Value {
    /// A ordem de uma coluna. Quem não tem a propriedade fica no fim nas duas direções, senão ordenar as fotos pela data esconderia todas embaixo do resto.
    pub fn compare(&self, other: &Self, is_descending: bool) -> Ordering {
        let rank = |value: &Self| match value {
            Self::Number(_) => 0,
            Self::Date(_) => 1,
            Self::Text(_) => 2,
            Self::None => 3,
        };
        let order = match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => cmp_names(a.as_bytes(), b.as_bytes()),
            _ => return rank(self).cmp(&rank(other)),
        };
        if is_descending {
            order.reverse()
        } else {
            order
        }
    }
}

/// Um valor e como ele aparece na lista, que quem formata é o Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub value: Value,
    pub shown: String,
}

impl Fact {
    fn text(text: String) -> Self {
        Self {
            value: Value::Text(text.clone()),
            shown: text,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        match &self.value {
            Value::None => out.push(0),
            Value::Number(number) => {
                out.push(1);
                out.extend(number.to_bits().to_le_bytes());
            }
            Value::Date(seconds) => {
                out.push(2);
                out.extend(seconds.to_le_bytes());
            }
            Value::Text(text) => {
                out.push(3);
                put_text(out, text.as_bytes());
            }
        }
        put_text(out, self.shown.as_bytes());
    }

    pub(crate) fn decode(from: &mut Reader) -> Option<Self> {
        let text = |from: &mut Reader| String::from_utf8(from.text()?).ok();
        let value = match from.u8()? {
            0 => Value::None,
            1 => Value::Number(f64::from_bits(from.u64()?)),
            2 => Value::Date(from.u64()?),
            3 => Value::Text(text(from)?),
            _ => return None,
        };
        Some(Self {
            value,
            shown: text(from)?,
        })
    }
}

/// Uma propriedade daqui junta as do sistema que querem dizer a mesma coisa: a largura de uma foto tem um nome, e a de um vídeo, outro. As que não são daqui vão direto para `one`.
fn joined(field: &str, one: &dyn Fn(&str) -> Fact) -> Fact {
    let first = |fields: [&str; 2]| {
        let mut all = fields.into_iter().map(one);
        all.find(|fact| fact.value != Value::None)
            .unwrap_or_default()
    };
    match field {
        WIDTH => first(["System.Image.HorizontalSize", "System.Video.FrameWidth"]),
        HEIGHT => first(["System.Image.VerticalSize", "System.Video.FrameHeight"]),
        BITRATE => first(["System.Video.TotalBitrate", "System.Audio.EncodingBitrate"]),
        DIMENSIONS => {
            let side = |field| match joined(field, one).value {
                Value::Number(side) => Some(side),
                _ => None,
            };
            let sides = side(WIDTH).zip(side(HEIGHT));
            sides.map_or_else(Fact::default, |(wide, tall)| Fact {
                value: Value::Number(area(wide, tall)),
                shown: format!("{wide} x {tall}"),
            })
        }
        field => one(field),
    }
}

pub fn is_sum(field: &str) -> bool {
    [CRC32, MD5, SHA1, SHA256].contains(&field)
}

pub fn is_run(field: &str) -> bool {
    [RUNS, LAST_RUN].contains(&field)
}

/// O que há para mostrar das aberturas. A data vai sem texto, porque quem a escreve é a janela, como nas outras datas dela.
pub fn run_fact(field: &str, run: Run) -> Fact {
    if run == Run::default() {
        // Zero é uma resposta: `aberturas:0` acha o que nunca foi aberto.
        let is_count = field == RUNS;
        return Fact {
            value: if is_count {
                Value::Number(0.0)
            } else {
                Value::None
            },
            shown: String::new(),
        };
    }
    if field == RUNS {
        Fact {
            value: Value::Number(run.count.into()),
            shown: run.count.to_string(),
        }
    } else {
        Fact {
            value: Value::Date(run.last),
            shown: String::new(),
        }
    }
}

/// O nome para o título da coluna. `None` se for uma do Windows, que só ele sabe dizer.
pub fn own_name(t: &Text, field: &str) -> Option<&'static str> {
    let at = OWN.iter().position(|own| *own == field)?;
    Some(t.own_fields[at])
}

/// Se vale a pena abrir um arquivo deste tipo atrás desta propriedade. Sem isto, ordenar o disco pela largura abriria cada programa e cada texto dele.
pub fn may_have(field: &str, name: &[u8], is_dir: bool) -> bool {
    if is_dir && (is_sum(field) || OWN.contains(&field)) {
        return false;
    }
    let is_media = [WIDTH, HEIGHT, DIMENSIONS, BITRATE].contains(&field)
        || ["Image.", "Photo.", "Media.", "Music.", "Audio.", "Video."]
            .iter()
            .any(|group| {
                field
                    .strip_prefix("System.")
                    .is_some_and(|f| f.starts_with(group))
            });
    let kind = Kind::of(is_dir, &folded(extension(name)));
    !is_media || matches!(kind, Kind::Picture | Kind::Video | Kind::Audio)
}

/// As dimensões num número só, para comparar e ordenar pelo tamanho da imagem. A fração desempata: 1920 por 1080 e 1080 por 1920 têm a mesma área e não são iguais.
pub fn area(wide: f64, tall: f64) -> f64 {
    wide * tall + wide / f64::from(1 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valores_passam_inteiros_de_um_processo_para_o_outro() {
        let facts = [
            Fact::default(),
            Fact::text("ação 🎉".into()),
            Fact {
                value: Value::Number(-1.5),
                shown: "-1,5".into(),
            },
            Fact {
                value: Value::Date(13_000_000_000),
                shown: String::new(),
            },
        ];
        let mut raw = Vec::new();
        facts.iter().for_each(|fact| fact.encode(&mut raw));
        let mut from = Reader(&raw);
        for fact in facts {
            assert_eq!(Fact::decode(&mut from), Some(fact));
        }
        assert_eq!(Fact::decode(&mut from), None);
        assert_eq!(Fact::decode(&mut Reader(&[9, 0, 0, 0, 0])), None);
    }

    #[test]
    fn quem_nao_tem_a_propriedade_fica_no_fim() {
        let text = |t: &str| Value::Text(t.into());
        let mut values = vec![Value::None, text("b"), text("Á"), Value::None, text("c")];
        values.sort_by(|a, b| a.compare(b, false));
        assert_eq!(
            values,
            [text("Á"), text("b"), text("c"), Value::None, Value::None]
        );
        values.sort_by(|a, b| a.compare(b, true));
        assert_eq!(
            values,
            [text("c"), text("b"), text("Á"), Value::None, Value::None]
        );
        let (a, b) = (Value::Number(2.0), Value::Number(10.0));
        assert_eq!(a.compare(&b, false), Ordering::Less);
        assert_eq!(a.compare(&b, true), Ordering::Greater);
    }

    #[test]
    fn so_abre_quem_pode_ter_a_propriedade() {
        assert!(may_have(WIDTH, b"a.jpg", false) && may_have(WIDTH, b"a.MKV", false));
        assert!(!may_have(WIDTH, b"a.rs", false) && !may_have(WIDTH, b"a.jpg", true));
        assert!(!may_have("System.Music.Artist", b"a.exe", false));
        assert!(may_have("System.Author", b"a.docx", false));
        assert!(may_have(MD5, b"a.exe", false) && !may_have(MD5, b"a", true));
    }
}
