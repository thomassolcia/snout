//! As buscas que a pessoa escolheu guardar.
//!
//! Diferente do histórico, aqui nada entra nem sai sozinho. Por isso uma lista cheia recusa a próxima em vez de esquecer a primeira, e uma que não pôde ser lida nunca é gravada por cima.

use crate::lists;
use snout::fold::folded;
use snout::kind::Kind;
use snout::terms::ignores_case;
use std::io;

/// Mais que isso não cabe num menu sem rolar.
pub const MOST: usize = 30;
/// O que ainda aparece inteiro numa linha de menu.
pub const LONGEST_NAME: usize = 60;
const NAME: &str = "Favorites";
/// Começa a linha de um favorito com nome. Uma versão de antes dos nomes não conhece esta marca e deixa a linha como está, em vez de tomar o nome por parte da busca.
const NAMED: &str = "named";

/// Uma busca e o filtro da barra que estava valendo com ela.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    /// Vazio enquanto a pessoa não escolher um.
    pub name: String,
    pub search: String,
    pub kind: Option<Kind>,
}

/// Um favorito que acabou de sair e o lugar em que ele estava. Quem se arrepende recebe os dois de volta, com o nome.
#[derive(Debug, PartialEq)]
pub struct Lost {
    favorite: Favorite,
    at: usize,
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
        (!search.is_empty() || kind.is_some()).then_some(Self {
            name: String::new(),
            search,
            kind,
        })
    }

    /// Um nome igual à busca não diz nada de novo, e guardado ele ficaria para trás.
    fn named(self, name: &str) -> Self {
        let mut name = lists::tidy(name);
        if name == self.search {
            name.clear();
        }
        Self { name, ..self }
    }

    /// Se os dois acham as mesmas coisas, com qualquer nome. Maiúsculas e acentos não mudam uma busca, a menos que ela peça.
    pub fn is_same(&self, other: &Self) -> bool {
        let is_like = || folded(self.search.as_bytes()) == folded(other.search.as_bytes());
        self.kind == other.kind
            && (self.search == other.search || (is_like() && ignores_case(&self.search)))
    }

    fn encode(&self) -> String {
        let line = format!("{}\t{}", tag(self.kind), self.search);
        if self.name.is_empty() {
            line
        } else {
            format!("{NAMED}\t{}\t{line}", self.name)
        }
    }

    fn decode(line: &str) -> Option<Self> {
        let (first, rest) = line.split_once('\t')?;
        if first == NAMED {
            let (name, line) = rest.split_once('\t')?;
            // Só um nome por linha, senão ela seria de outra coisa.
            let is_plain = !line.starts_with(NAMED);
            return Some(is_plain.then(|| Self::decode(line))??.named(name));
        }
        // O último tipo é o de tudo o que não tem filtro na barra.
        let kinds = Kind::ALL[..8].iter().copied().map(Some);
        let kind = std::iter::once(None)
            .chain(kinds)
            .find(|kind| tag(*kind) == first)?;
        Self::new(rest, kind)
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

/// Na ordem em que foram guardados ou na que a pessoa escolheu.
pub fn load(key: &str) -> io::Result<Vec<Favorite>> {
    let lines = lists::load(key, NAME)?;
    Ok(lines.iter().filter_map(|l| Favorite::decode(l)).collect())
}

/// O lugar deste entre as linhas guardadas. Uma linha que esta versão não entende não é de ninguém, e fica como está porque pode ser de uma mais nova.
fn place(lines: &[String], this: &Favorite) -> Option<usize> {
    let is_this = |line: &String| Favorite::decode(line).is_some_and(|old| old.is_same(this));
    lines.iter().position(is_this)
}

/// Guarda, ou tira se já estava guardado. O que saiu por último fica em `lost`, e volta igual se for guardado de novo.
pub fn toggle(key: &str, this: &Favorite, lost: &mut Option<Lost>) -> io::Result<Change> {
    if let Some(gone) = remove(key, this)? {
        *lost = Some(gone);
        return Ok(Change::Removed);
    }
    let mut lines = lists::load(key, NAME)?;
    if lines.len() >= MOST {
        return Ok(Change::Full);
    }
    match lost.take_if(|lost| lost.favorite.is_same(this)) {
        Some(old) => lines.insert(old.at.min(lines.len()), old.favorite.encode()),
        None => lines.push(this.encode()),
    }
    lists::save(key, NAME, &lines)?;
    Ok(Change::Added)
}

/// `None` se ele já não estava guardado.
pub fn remove(key: &str, this: &Favorite) -> io::Result<Option<Lost>> {
    let mut lines = lists::load(key, NAME)?;
    let Some(at) = place(&lines, this) else {
        return Ok(None);
    };
    let favorite = Favorite::decode(&lines[at]);
    // Outro programa pode ter escrito o mesmo duas vezes.
    while let Some(at) = place(&lines, this) {
        lines.remove(at);
    }
    lists::save(key, NAME, &lines)?;
    Ok(favorite.map(|favorite| Lost { favorite, at }))
}

/// Dá um nome, ou tira o que ele tinha se `name` estiver em branco. `None` se ele não está mais guardado.
pub fn rename(key: &str, this: &Favorite, name: &str) -> io::Result<Option<Favorite>> {
    let mut lines = lists::load(key, NAME)?;
    let Some(at) = place(&lines, this) else {
        return Ok(None);
    };
    let new = this.clone().named(name);
    lines[at] = new.encode();
    lists::save(key, NAME, &lines)?;
    Ok(Some(new))
}

/// Troca de lugar com o vizinho de cima ou de baixo. Quem já está na ponta fica onde está.
pub fn shift(key: &str, this: &Favorite, is_up: bool) -> io::Result<()> {
    let mut lines = lists::load(key, NAME)?;
    let Some(at) = place(&lines, this) else {
        return Ok(());
    };
    // Uma linha que não aparece para a pessoa não conta como vizinho.
    let shown = |other: &usize| Favorite::decode(&lines[*other]).is_some();
    let other = if is_up {
        (0..at).rev().find(shown)
    } else {
        (at + 1..lines.len()).find(shown)
    };
    if let Some(other) = other {
        lines.swap(at, other);
        lists::save(key, NAME, &lines)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn of(search: &str, kind: Option<Kind>) -> Favorite {
        Favorite::new(search, kind).unwrap()
    }

    /// Sem se arrepender de nada.
    fn toggle(key: &str, this: &Favorite) -> io::Result<Change> {
        super::toggle(key, this, &mut None)
    }

    #[test]
    fn maiusculas_so_contam_na_busca_que_pede() {
        let is_same = |a, b| of(a, None).is_same(&of(b, None));
        assert!(is_same("Praia", "praia"));
        assert!(is_same("case:<Praia>", "case:<Praia>"));
        assert!(!is_same("case:<Praia>", "case:<praia>"));
        assert!(!is_same("a case:Praia", "a case:praia"));
    }

    fn searches(key: &str) -> Vec<String> {
        load(key).unwrap().into_iter().map(|f| f.search).collect()
    }

    #[test]
    fn nome_vai_e_volta_e_em_branco_some() {
        let key = &TestKey::new("favoritos-nome").0;
        let photos = of("fotos\\praia", Some(Kind::Picture));
        toggle(key, &photos).unwrap();
        toggle(key, &of("contrato", None)).unwrap();
        let named = rename(key, &photos, "  Férias\t& 🎉 ").unwrap().unwrap();
        assert_eq!(named.name, "Férias & 🎉");
        assert!(named.is_same(&photos));
        assert_eq!(load(key).unwrap(), [named.clone(), of("contrato", None)]);
        // Os três jeitos de ficar sem nome.
        for blank in ["", "   ", "fotos\\praia"] {
            rename(key, &photos, "Férias").unwrap();
            assert_eq!(rename(key, &named, blank).unwrap(), Some(photos.clone()));
            assert_eq!(load(key).unwrap()[0], photos);
        }
        // Só o filtro também pode ter um.
        let videos = of("", Some(Kind::Video));
        toggle(key, &videos).unwrap();
        rename(key, &videos, "all").unwrap();
        assert_eq!(load(key).unwrap()[2].name, "all");
        assert_eq!(rename(key, &of("outro", None), "x").unwrap(), None);
        assert_eq!(load(key).unwrap().len(), 3);
    }

    #[test]
    fn ordem_muda_um_lugar_por_vez_e_para_nas_pontas() {
        let key = &TestKey::new("favoritos-ordem").0;
        // A do meio é de outra versão, e não aparece para ninguém.
        let lines = ["all\ta", "all\tb", "font\tarial", "all\tc"];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        let b = of("b", None);
        for (is_up, expected) in [
            (false, ["a", "c", "b"]),
            (false, ["a", "c", "b"]),
            (true, ["a", "b", "c"]),
            (true, ["b", "a", "c"]),
            (true, ["b", "a", "c"]),
        ] {
            shift(key, &b, is_up).unwrap();
            assert_eq!(searches(key), expected);
            assert_eq!(lists::load(key, NAME).unwrap()[2], "font\tarial");
        }
        shift(key, &of("outro", None), true).unwrap();
        assert_eq!(searches(key), ["b", "a", "c"]);
    }

    /// Um Ctrl+D sem querer não pode custar o nome e o lugar.
    #[test]
    fn quem_se_arrepende_recebe_o_nome_e_o_lugar_de_volta() {
        let key = &TestKey::new("favoritos-volta").0;
        for search in ["a", "b", "c"] {
            toggle(key, &of(search, None)).unwrap();
        }
        let b = of("b", None);
        rename(key, &b, "Contas").unwrap();
        let before = load(key).unwrap();
        let mut lost = None;
        for _ in 0..2 {
            let change = super::toggle(key, &b, &mut lost).unwrap();
            assert_eq!(change, Change::Removed);
            assert_eq!(searches(key), ["a", "c"]);
            // Guardar outro no meio do caminho não gasta o que saiu.
            super::toggle(key, &of("d", None), &mut lost).unwrap();
            toggle(key, &of("d", None)).unwrap();
            let change = super::toggle(key, &b, &mut lost).unwrap();
            assert_eq!(change, Change::Added);
            assert_eq!(load(key).unwrap(), before);
            assert_eq!(lost, None);
        }
        // O lugar pode não existir mais.
        super::toggle(key, &of("c", None), &mut lost).unwrap();
        remove(key, &of("a", None)).unwrap();
        remove(key, &b).unwrap();
        super::toggle(key, &of("c", None), &mut lost).unwrap();
        assert_eq!(searches(key), ["c"]);
        assert_eq!(remove(key, &b).unwrap(), None);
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
        let photo = of("foto", None);
        assert!(toggle(&key.0, &photo).is_err());
        assert!(remove(&key.0, &photo).is_err());
        assert!(rename(&key.0, &photo, "x").is_err());
        assert!(shift(&key.0, &photo, true).is_err());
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
            "named\tsem busca",
            "named\ta\tnamed\tb\tall\tx",
            "all\tfoto",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(load(key).unwrap(), [of("foto", None)]);
        toggle(key, &of("foto", None)).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), lines[..6]);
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
            let named = of("x", kind).named("Um nome");
            assert_eq!(named.encode(), format!("named\tUm nome\t{line}"));
            assert_eq!(Favorite::decode(&named.encode()), Some(named));
        }
    }

    #[test]
    fn so_o_filtro_ja_vale_e_nada_nao() {
        assert_eq!(Favorite::new("  ", None), None);
        let videos = of("", Some(Kind::Video));
        assert_eq!(Favorite::decode(&videos.encode()), Some(videos));
    }
}
