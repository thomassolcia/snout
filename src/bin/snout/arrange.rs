//! O que a tela dos favoritos mostra, linha por linha, e até onde cada uma anda.

use crate::favorites::Favorite;
use snout::kind::Kind;
use snout::text::{Text, plain};

/// A posição de cada filtro nos textos e na barra: primeiro "Tudo", depois os tipos.
pub fn filter_place(kind: Option<Kind>) -> usize {
    kind.map_or(0, |kind| kind as usize + 1)
}

pub fn filter_name(t: &Text, kind: Option<Kind>) -> String {
    plain(t.filters[filter_place(kind)])
}

/// Como o favorito se chama: o nome que a pessoa deu ou a própria busca. Um que é só o filtro tem o nome dele.
pub fn title(t: &Text, this: &Favorite) -> String {
    let title = [&this.name, &this.search]
        .into_iter()
        .find(|s| !s.is_empty());
    title.map_or_else(|| filter_name(t, this.kind), String::clone)
}

/// O filtro, se o título já não for ele.
pub fn filter(t: &Text, this: &Favorite) -> Option<String> {
    let is_said = this.name.is_empty() && this.search.is_empty();
    let kind = this.kind.filter(|_| !is_said);
    kind.map(|kind| filter_name(t, Some(kind)))
}

/// O que o título não diz: a busca, se ele for um nome, e o filtro.
pub fn detail(t: &Text, this: &Favorite) -> String {
    let search = (!this.name.is_empty() && !this.search.is_empty()).then(|| this.search.clone());
    let parts: Vec<String> = search.into_iter().chain(filter(t, this)).collect();
    parts.join(" · ")
}

/// Uma linha da lista, com o lugar do favorito dela. A de uma pasta fica em cima dos favoritos que estão nela, e o lugar é o do primeiro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Folder(usize),
    One(usize),
}

impl Row {
    pub fn place(self) -> usize {
        let (Self::Folder(at) | Self::One(at)) = self;
        at
    }
}

/// `all` já vem com os de cada pasta juntos.
pub fn rows(all: &[Favorite]) -> Vec<Row> {
    let mut rows = Vec::with_capacity(all.len());
    let mut at = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        if !group[0].folder.is_empty() {
            rows.push(Row::Folder(at));
        }
        rows.extend((at..).take(group.len()).map(Row::One));
        at += group.len();
    }
    rows
}

/// Se a linha pode subir e se pode descer. Um favorito de uma pasta só anda dentro dela.
pub fn ways(all: &[Favorite], row: Row) -> [bool; 2] {
    let at = row.place();
    let mut start = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        let end = start + group.len();
        if at < end {
            let is_inside = row == Row::One(at) && !group[0].folder.is_empty();
            return if is_inside {
                [at > start, at + 1 < end]
            } else {
                [start > 0, end < all.len()]
            };
        }
        start = end;
    }
    [false; 2]
}

/// Onde este favorito está agora, ou a pasta dele.
pub fn find(all: &[Favorite], this: &Favorite, is_folder: bool) -> Option<Row> {
    let at = all.iter().position(|old| old.is_same(this))?;
    let first = all.iter().position(|old| old.is_beside(&all[at]));
    Some(match first.filter(|_| is_folder) {
        Some(first) => Row::Folder(first),
        None => Row::One(at),
    })
}

/// As pastas que existem, na ordem em que aparecem.
pub fn folders(all: &[Favorite]) -> Vec<String> {
    let groups = all.chunk_by(Favorite::is_beside);
    let names = groups.map(|group| &group[0].folder);
    names.filter(|name| !name.is_empty()).cloned().collect()
}

/// Se já há outra pasta com o nome que esta passaria a ter.
pub fn is_taken(all: &[Favorite], this: &Favorite, name: &str) -> bool {
    let new = Favorite {
        folder: name.trim().to_owned(),
        ..this.clone()
    };
    let is_other = |old: &Favorite| old.is_beside(&new) && !old.is_beside(this);
    all.iter().any(is_other)
}

/// Um nome que nenhuma pasta tem ainda.
pub fn new_folder(t: &Text, all: &[Favorite]) -> String {
    let is_free = |name: &String| all.iter().all(|this| this.folder != *name);
    let first = std::iter::once(t.new_folder_name.to_owned());
    let mut names = first.chain((2..).map(|n| format!("{} {n}", t.new_folder_name)));
    names.find(is_free).unwrap_or_default()
}

/// A linha como um leitor de tela a diz.
pub fn spoken(t: &Text, all: &[Favorite], row: Row) -> String {
    let folder = |this: &Favorite| t.folder_row.replace('*', &this.folder);
    let this = &all[row.place()];
    if let Row::Folder(_) = row {
        return folder(this);
    }
    let mut parts = vec![title(t, this), detail(t, this)];
    if !this.folder.is_empty() {
        parts.push(folder(this));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn leitor_de_tela_ouve_o_nome_e_o_que_ele_procura() {
        for t in BOTH {
            let of = |this: &Favorite| spoken(t, std::slice::from_ref(this), Row::One(0));
            let mut this = Favorite::new("fotos & praia", Some(Kind::Picture)).unwrap();
            let filter = detail(t, &this);
            assert_eq!(of(&this), format!("fotos & praia, {filter}"));
            this.name = "Férias".into();
            let line = format!("Férias, fotos & praia · {filter}");
            assert_eq!(of(&this), line);
            let plain = Favorite::new("contrato", None).unwrap();
            assert_eq!(of(&plain), "contrato");
            // Quem não vê a linha mais para dentro precisa ouvir de que pasta ela é.
            this.folder = "2025".into();
            let folder = spoken(t, std::slice::from_ref(&this), Row::Folder(0));
            assert!(folder.ends_with("2025") && folder != "2025");
            assert_eq!(of(&this), format!("{line}, {folder}"));
        }
    }

    fn all(places: &[&str]) -> Vec<Favorite> {
        let one = |(at, folder): (usize, &&str)| Favorite {
            folder: (*folder).to_owned(),
            ..Favorite::new(&at.to_string(), None).unwrap()
        };
        places.iter().enumerate().map(one).collect()
    }

    #[test]
    fn pasta_ganha_uma_linha_em_cima_dos_favoritos_dela() {
        let all = all(&["", "a", "a", "", "b"]);
        let expected = [
            Row::One(0),
            Row::Folder(1),
            Row::One(1),
            Row::One(2),
            Row::One(3),
            Row::Folder(4),
            Row::One(4),
        ];
        assert_eq!(rows(&all), expected);
        assert_eq!(rows(&[]), []);
        for (row, can) in expected.into_iter().zip([
            [false, true],
            [true, true],
            // Dentro da pasta, só até as pontas dela.
            [false, true],
            [true, false],
            [true, true],
            [true, false],
            [false, false],
        ]) {
            assert_eq!(ways(&all, row), can, "{row:?}");
        }
    }

    #[test]
    fn pasta_nova_nao_repete_nome() {
        for t in BOTH {
            let first = new_folder(t, &[]);
            assert_eq!(first, t.new_folder_name);
            let second = new_folder(t, &all(&["", &first]));
            assert_eq!(second, format!("{first} 2"));
            assert_eq!(new_folder(t, &all(&[&second])), first);
        }
    }

    #[test]
    fn linha_e_achada_depois_de_mudar_de_lugar() {
        let all = all(&["", "a", "a", "b"]);
        assert_eq!(find(&all, &all[2], false), Some(Row::One(2)));
        assert_eq!(find(&all, &all[2], true), Some(Row::Folder(1)));
        // Quem não está em pasta nenhuma não tem a linha de uma.
        assert_eq!(find(&all, &all[0], true), Some(Row::One(0)));
        let gone = Favorite::new("outro", None).unwrap();
        assert_eq!(find(&all, &gone, false), None);
        assert_eq!(folders(&all), ["a", "b"]);
        // Maiúsculas não fazem outra pasta, e o próprio nome dela não está tomado.
        assert!(is_taken(&all, &all[1], " B "));
        assert!(!is_taken(&all, &all[1], "A") && !is_taken(&all, &all[1], "c"));
    }
}
