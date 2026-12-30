//! As buscas que a pessoa escolheu guardar.
//!
//! Diferente do histórico, aqui nada entra nem sai sozinho. Por isso uma lista cheia recusa a próxima em vez de esquecer a primeira, e uma que não pôde ser lida nunca é gravada por cima.

use crate::lists;
use snout::fold::folded;
use snout::kind::Kind;
use std::io;

/// Mais que isso não cabe num menu sem rolar.
pub const MOST: usize = 30;
const NAME: &str = "Favorites";

/// Uma busca e o filtro da barra que estava valendo com ela.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub search: String,
    pub kind: Option<Kind>,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Added,
    Removed,
    /// Não mudou nada, porque não cabe mais nenhum.
    Full,
}

impl Favorite {
    /// `None` se a janela está mostrando tudo, porque aí não há o que guardar.
    pub fn new(search: &str, kind: Option<Kind>) -> Option<Self> {
        let search = lists::tidy(search);
        (!search.is_empty() || kind.is_some()).then_some(Self { search, kind })
    }

    /// Se os dois acham as mesmas coisas. Maiúsculas e acentos não mudam uma busca.
    pub fn is_same(&self, other: &Self) -> bool {
        self.kind == other.kind && folded(self.search.as_bytes()) == folded(other.search.as_bytes())
    }

    fn encode(&self) -> String {
        format!("{}\t{}", tag(self.kind), self.search)
    }

    fn decode(line: &str) -> Option<Self> {
        let (name, search) = line.split_once('\t')?;
        // O último tipo é o de tudo o que não tem filtro na barra.
        let kinds = Kind::ALL[..8].iter().copied().map(Some);
        let kind = std::iter::once(None)
            .chain(kinds)
            .find(|kind| tag(*kind) == name)?;
        Self::new(search, kind)
    }
}

/// O nome do filtro no registro. Estes nomes não podem mudar, senão os favoritos de quem já usa se perdem.
fn tag(kind: Option<Kind>) -> &'static str {
    match kind {
        None => "all",
        Some(Kind::Folder) => "folder",
        Some(Kind::Document) => "document",
        Some(Kind::Picture) => "picture",
        Some(Kind::Video) => "video",
        Some(Kind::Audio) => "audio",
        Some(Kind::Archive) => "archive",
        Some(Kind::Program) => "program",
        Some(Kind::Code) => "code",
        Some(Kind::Other) => "other",
    }
}

/// Na ordem em que foram guardados.
pub fn load(key: &str) -> io::Result<Vec<Favorite>> {
    let lines = lists::load(key, NAME)?;
    Ok(lines.iter().filter_map(|l| Favorite::decode(l)).collect())
}

/// Guarda, ou tira se já estava guardado.
pub fn toggle(key: &str, this: &Favorite) -> io::Result<Change> {
    let mut lines = lists::load(key, NAME)?;
    let many = lines.len();
    // Uma linha que esta versão não entende fica como está, porque pode ser de uma mais nova.
    lines.retain(|line| !Favorite::decode(line).is_some_and(|old| old.is_same(this)));
    let change = if lines.len() < many {
        Change::Removed
    } else if many >= MOST {
        return Ok(Change::Full);
    } else {
        lines.push(this.encode());
        Change::Added
    };
    lists::save(key, NAME, &lines)?;
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn of(search: &str, kind: Option<Kind>) -> Favorite {
        Favorite::new(search, kind).unwrap()
    }

    #[test]
    fn guardar_de_novo_tira() {
        let key = &TestKey::new("favoritos").0;
        let (big, photos) = (
            of("tamanho:>1gb", None),
            of("\"São João\" & 🎉", Some(Kind::Picture)),
        );
        assert_eq!(load(key).unwrap(), []);
        assert_eq!(toggle(key, &big).unwrap(), Change::Added);
        assert_eq!(toggle(key, &photos).unwrap(), Change::Added);
        assert_eq!(load(key).unwrap(), [big.clone(), photos.clone()]);
        // A mesma busca em outro filtro é outro favorito.
        let videos = of("tamanho:>1gb", Some(Kind::Video));
        assert_eq!(toggle(key, &videos).unwrap(), Change::Added);
        // Escrita de outro jeito continua a mesma.
        let shouted = of("  TAMANHO:>1GB ", None);
        assert_eq!(toggle(key, &shouted).unwrap(), Change::Removed);
        assert_eq!(load(key).unwrap(), [photos.clone(), videos.clone()]);
        assert_eq!(toggle(key, &photos).unwrap(), Change::Removed);
        assert_eq!(toggle(key, &videos).unwrap(), Change::Removed);
        assert_eq!(load(key).unwrap(), []);
    }

    #[test]
    fn lista_cheia_nao_esquece_nenhum() {
        let key = &TestKey::new("favoritos-cheio").0;
        // O texto mais comprido que o campo de busca aceita.
        let long = "é".repeat(snout::protocol::MAX_TEXT / 4 - 3);
        let all: Vec<Favorite> = (0..MOST)
            .map(|i| of(&format!("{i:03}{long}"), None))
            .collect();
        for this in &all {
            assert_eq!(toggle(key, this).unwrap(), Change::Added);
        }
        assert_eq!(toggle(key, &of("mais um", None)).unwrap(), Change::Full);
        assert_eq!(load(key).unwrap(), all);
        // Tirar continua valendo, e abre lugar.
        assert_eq!(toggle(key, &all[3]).unwrap(), Change::Removed);
        assert_eq!(toggle(key, &of("mais um", None)).unwrap(), Change::Added);
        assert_eq!(load(key).unwrap().len(), MOST);
    }

    #[test]
    fn o_que_nao_foi_lido_nao_e_gravado_por_cima() {
        let key = TestKey::new("favoritos-estragado");
        key.spoil(NAME);
        assert!(toggle(&key.0, &of("foto", None)).is_err());
        assert!(load(&key.0).is_err(), "o que estava lá foi trocado");
    }

    #[test]
    fn linha_de_outra_versao_fica_no_lugar() {
        let key = &TestKey::new("favoritos-futuro").0;
        let lines = [
            "font\tarial",
            "sem filtro",
            "other\tx",
            "all\t",
            "all\tfoto",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(load(key).unwrap(), [of("foto", None)]);
        toggle(key, &of("foto", None)).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), lines[..4]);
    }

    #[test]
    fn nomes_no_registro_nao_mudam() {
        let names = [
            (None, "all\tx"),
            (Some(Kind::Folder), "folder\tx"),
            (Some(Kind::Document), "document\tx"),
            (Some(Kind::Picture), "picture\tx"),
            (Some(Kind::Video), "video\tx"),
            (Some(Kind::Audio), "audio\tx"),
            (Some(Kind::Archive), "archive\tx"),
            (Some(Kind::Program), "program\tx"),
            (Some(Kind::Code), "code\tx"),
        ];
        for (kind, line) in names {
            assert_eq!(of("x", kind).encode(), line);
            assert_eq!(Favorite::decode(line), Some(of("x", kind)));
        }
    }

    #[test]
    fn so_o_filtro_ja_vale_e_nada_nao() {
        assert_eq!(Favorite::new("  ", None), None);
        let videos = of("", Some(Kind::Video));
        assert_eq!(Favorite::decode(&videos.encode()), Some(videos));
    }
}
