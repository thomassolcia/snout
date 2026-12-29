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
/// Começa a linha de um favorito que está numa pasta, antes até do nome, e pelo mesmo motivo.
const INSIDE: &str = "in";

/// Uma busca e o filtro da barra que estava valendo com ela.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    /// Vazio enquanto a pessoa não escolher um.
    pub name: String,
    /// A pasta em que ele está, ou vazio. Uma pasta não existe sozinha: ela é o que os favoritos dela dizem.
    pub folder: String,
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
            folder: String::new(),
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

    /// Se os dois estão na mesma pasta.
    pub fn is_beside(&self, other: &Self) -> bool {
        !self.folder.is_empty() && is_same_folder(&self.folder, &other.folder)
    }

    fn encode(&self) -> String {
        let mut line = format!("{}\t{}", tag(self.kind), self.search);
        for (mark, value) in [(NAMED, &self.name), (INSIDE, &self.folder)] {
            if !value.is_empty() {
                line = format!("{mark}\t{value}\t{line}");
            }
        }
        line
    }

    fn decode(line: &str) -> Option<Self> {
        let (folder, line) = marked(line, INSIDE)?;
        let (name, line) = marked(line, NAMED)?;
        let (first, rest) = line.split_once('\t')?;
        // O último tipo é o de tudo o que não tem filtro na barra.
        let kinds = Kind::ALL[..8].iter().copied().map(Some);
        let kind = std::iter::once(None)
            .chain(kinds)
            .find(|kind| tag(*kind) == first)?;
        let this = Self::new(rest, kind)?.named(name);
        Some(Self {
            folder: lists::tidy(folder),
            ..this
        })
    }
}

/// O que a marca do começo da linha diz, se ela estiver lá, e o resto da linha.
fn marked<'a>(line: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    match line.split_once('\t')? {
        (first, rest) if first == mark => rest.split_once('\t'),
        _ => Some(("", line)),
    }
}

/// Como numa busca, maiúsculas e acentos não fazem outra pasta.
fn is_same_folder(a: &str, b: &str) -> bool {
    folded(a.as_bytes()) == folded(b.as_bytes())
}

/// Os que estão fora de pastas, um por um, e cada pasta inteira no lugar do primeiro dela.
type Groups = Vec<Vec<Favorite>>;

fn gathered(all: impl IntoIterator<Item = Favorite>) -> Groups {
    let mut groups = Groups::new();
    for this in all {
        match groups.iter_mut().find(|group| group[0].is_beside(&this)) {
            Some(group) => group.push(this),
            None => groups.push(vec![this]),
        }
    }
    groups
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

/// Na ordem em que foram guardados ou na que a pessoa escolheu, com os de uma pasta sempre juntos.
pub fn load(key: &str) -> io::Result<Vec<Favorite>> {
    let lines = lists::load(key, NAME)?;
    let all = lines.iter().filter_map(|line| Favorite::decode(line));
    Ok(gathered(all).into_iter().flatten().collect())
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

/// Muda a ordem ou as pastas. `change` devolve se mexeu em alguma coisa. Uma linha que esta versão não entende fica no lugar em que estava.
fn arrange(key: &str, change: impl FnOnce(&mut Groups) -> bool) -> io::Result<bool> {
    let mut lines = lists::load(key, NAME)?;
    let (places, all): (Vec<_>, Vec<_>) = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| Some((at, Favorite::decode(line)?)))
        .unzip();
    let mut groups = gathered(all);
    if !change(&mut groups) {
        return Ok(false);
    }
    for (at, this) in places.into_iter().zip(groups.into_iter().flatten()) {
        lines[at] = this.encode();
    }
    lists::save(key, NAME, &lines)?;
    Ok(true)
}

/// Em que grupo este está, e em que lugar dele.
fn find(groups: &Groups, this: &Favorite) -> Option<(usize, usize)> {
    let mut places = groups.iter().enumerate();
    places.find_map(|(at, group)| Some((at, group.iter().position(|old| old.is_same(this))?)))
}

/// Troca de lugar com o vizinho de cima ou de baixo. Quem já está na ponta fica onde está.
fn step<T>(all: &mut [T], at: usize, is_up: bool) -> bool {
    let other = if is_up {
        at.checked_sub(1)
    } else {
        Some(at + 1).filter(|other| *other < all.len())
    };
    if let Some(other) = other {
        all.swap(at, other);
    }
    other.is_some()
}

/// Um que está numa pasta só anda dentro dela, e um que está fora passa por cima da pasta inteira.
pub fn shift(key: &str, this: &Favorite, is_up: bool) -> io::Result<()> {
    let moved = arrange(key, |groups| match find(groups, this) {
        Some((at, inside)) if !groups[at][inside].folder.is_empty() => {
            step(&mut groups[at], inside, is_up)
        }
        Some((at, _)) => step(groups, at, is_up),
        None => false,
    });
    moved.map(drop)
}

/// Como acima, com a pasta em que este está.
pub fn shift_folder(key: &str, this: &Favorite, is_up: bool) -> io::Result<()> {
    let moved = arrange(key, |groups| {
        find(groups, this).is_some_and(|(at, _)| step(groups, at, is_up))
    });
    moved.map(drop)
}

/// Põe no fim de uma pasta, que passa a existir se ainda não existia, ou tira da que ele estava se `folder` for vazio.
pub fn file(key: &str, this: &Favorite, folder: &str) -> io::Result<()> {
    let folder = lists::tidy(folder);
    let moved = arrange(key, |groups| {
        let Some((mut at, inside)) = find(groups, this) else {
            return false;
        };
        let mut this = groups[at].remove(inside);
        if groups[at].is_empty() {
            groups.remove(at);
        } else {
            // Quem sai de uma pasta fica logo abaixo dela.
            at += 1;
        }
        this.folder = folder;
        match groups.iter_mut().find(|group| group[0].is_beside(&this)) {
            Some(group) => {
                // O nome escrito de outro jeito não pode dividir a pasta.
                this.folder.clone_from(&group[0].folder);
                group.push(this);
            }
            None => groups.insert(at, vec![this]),
        }
        true
    });
    moved.map(drop)
}

/// Troca o nome de uma pasta ou, com `to` vazio, a desfaz sem perder nenhum favorito. Devolve `false` se ela não existe mais ou se já há outra com o nome novo, porque as duas virariam uma só.
pub fn rename_folder(key: &str, from: &str, to: &str) -> io::Result<bool> {
    let to = lists::tidy(to);
    arrange(key, |groups| {
        let is_taken = !is_same_folder(from, &to)
            && !to.is_empty()
            && groups.iter().any(|g| is_same_folder(&g[0].folder, &to));
        let group = groups
            .iter_mut()
            .find(|group| !group[0].folder.is_empty() && is_same_folder(&group[0].folder, from));
        let Some(group) = group.filter(|_| !is_taken) else {
            return false;
        };
        for this in group {
            this.folder.clone_from(&to);
        }
        true
    })
}

#[cfg(test)]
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

    /// Cada favorito com a pasta na frente, na ordem em que aparecem.
    fn tree(key: &str) -> String {
        let all = load(key).unwrap();
        let line = |f: &Favorite| format!("{}/{}", f.folder, f.search);
        all.iter().map(line).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn pasta_junta_os_favoritos_e_some_com_o_ultimo() {
        let key = &TestKey::new("favoritos-pasta").0;
        for search in ["a", "b", "c", "d"] {
            toggle(key, &of(search, None)).unwrap();
        }
        let put = |search, folder| {
            file(key, &of(search, None), folder).unwrap();
            tree(key)
        };
        // A pasta nasce no lugar do primeiro, e quem chega depois vai para o fim dela.
        assert_eq!(put("b", " Fotos "), "/a Fotos/b /c /d");
        assert_eq!(put("d", "FÓTOS"), "/a Fotos/b Fotos/d /c");
        assert_eq!(put("a", "fotos"), "Fotos/b Fotos/d Fotos/a /c");
        // Ir de uma pasta para outra, e sair dela, deixam o favorito por perto.
        assert_eq!(put("d", "Contas"), "Fotos/b Fotos/a Contas/d /c");
        assert_eq!(put("b", ""), "Fotos/a /b Contas/d /c");
        assert_eq!(put("d", ""), "Fotos/a /b /d /c");
        assert_eq!(put("outro", "Fotos"), "Fotos/a /b /d /c");
        // O nome do favorito não se perde no caminho, nem a pasta quando ele muda de nome ou sai sem querer.
        let a = of("a", None);
        rename(key, &load(key).unwrap()[0], "Praia").unwrap();
        let before = load(key).unwrap();
        assert_eq!((&*before[0].name, &*before[0].folder), ("Praia", "Fotos"));
        let mut lost = None;
        super::toggle(key, &a, &mut lost).unwrap();
        assert_eq!(tree(key), "/b /d /c");
        super::toggle(key, &a, &mut lost).unwrap();
        assert_eq!(load(key).unwrap(), before);
    }

    #[test]
    fn pasta_anda_inteira_e_quem_esta_nela_so_la_dentro() {
        let key = &TestKey::new("favoritos-pasta-ordem").0;
        // Guardados fora de ordem, como ficariam se uma versão antiga tivesse mexido neles.
        let lines = [
            "all\ta",
            "in\tF\tall\tb",
            "font\tx",
            "all\tc",
            "in\tF\tall\td",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(tree(key), "/a F/b F/d /c");
        let (a, b) = (of("a", None), of("b", None));
        let go = |this, is_up| {
            shift(key, this, is_up).unwrap();
            tree(key)
        };
        assert_eq!(go(&b, true), "/a F/b F/d /c");
        assert_eq!(go(&b, false), "/a F/d F/b /c");
        assert_eq!(go(&b, false), "/a F/d F/b /c");
        assert_eq!(go(&a, false), "F/d F/b /a /c");
        shift_folder(key, &b, false).unwrap();
        assert_eq!(tree(key), "/a F/d F/b /c");
        shift_folder(key, &b, false).unwrap();
        shift_folder(key, &b, false).unwrap();
        assert_eq!(tree(key), "/a /c F/d F/b");
        assert_eq!(lists::load(key, NAME).unwrap()[2], "font\tx");
    }

    #[test]
    fn pasta_troca_de_nome_sem_engolir_outra() {
        let key = &TestKey::new("favoritos-pasta-nome").0;
        for (search, folder) in [("a", "Fotos"), ("b", "Contas"), ("c", "Fotos")] {
            toggle(key, &of(search, None)).unwrap();
            file(key, &of(search, None), folder).unwrap();
        }
        let call = |from, to| {
            let done = rename_folder(key, from, to).unwrap();
            (done, tree(key))
        };
        let before = "Fotos/a Fotos/c Contas/b".to_owned();
        assert_eq!(call("Fotos", "contas"), (false, before.clone()));
        assert_eq!(call("Outra", "Nova"), (false, before.clone()));
        assert_eq!(call("", "Nova"), (false, before));
        // A mesma pasta escrita de outro jeito é ela mesma.
        assert_eq!(call("Fotos", "FOTOS").1, "FOTOS/a FOTOS/c Contas/b");
        assert_eq!(call("fotos", " Férias ").1, "Férias/a Férias/c Contas/b");
        assert_eq!(call("Férias", ""), (true, "/a /c Contas/b".into()));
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
        assert!(shift_folder(&key.0, &photo, true).is_err());
        assert!(file(&key.0, &photo, "x").is_err());
        assert!(rename_folder(&key.0, "x", "y").is_err());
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
            "named\ta\tin\tb\tall\tx",
            "in\tsem busca",
            "in\ta\tin\tb\tall\tx",
            "all\tfoto",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(load(key).unwrap(), [of("foto", None)]);
        toggle(key, &of("foto", None)).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), lines[..9]);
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
            assert_eq!(Favorite::decode(&named.encode()), Some(named.clone()));
            let inside = Favorite {
                folder: "Uma pasta".into(),
                ..named
            };
            let line = format!("in\tUma pasta\tnamed\tUm nome\t{line}");
            assert_eq!(inside.encode(), line);
            assert_eq!(Favorite::decode(&line), Some(inside));
        }
    }

    #[test]
    fn so_o_filtro_ja_vale_e_nada_nao() {
        assert_eq!(Favorite::new("  ", None), None);
        let videos = of("", Some(Kind::Video));
        assert_eq!(Favorite::decode(&videos.encode()), Some(videos));
    }
}
