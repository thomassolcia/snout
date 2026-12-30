//! As teclas de cada comando, numa tabela só. É dela que saem o que a tecla faz e o que os menus mostram ao lado da linha.
//!
//! O que não é um comando de menu fica em `App::key`: as setas, o Tab, o Esc e as letras, que dependem de onde o teclado está.
//!
//! A pessoa pode trocar a de qualquer comando na tela de `shortcuts`. Só o que ela mudou fica guardado e na memória, e quem não mudou nada só tem a tabela, que já faz parte do programa.

use super::menu::{
    self,
    Command::{self, *},
};
use super::tabs::Tabbing;
use super::zoom::Zoom;
use crate::actions::Action;
use crate::cells::Look;
use crate::lists;
use crate::tastes::Taste;
use snout::hotkey::HotKey;
use snout::how::Manner;
use snout::kind::Kind;
use snout::text::Text;
use std::io;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

const NONE: u8 = 0;
const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

const fn on(marks: u8, key: VIRTUAL_KEY) -> HotKey {
    HotKey {
        ctrl: marks & CTRL != 0,
        alt: marks & ALT != 0,
        shift: marks & SHIFT != 0,
        key,
    }
}

/// Um comando pode ter mais de uma, e a primeira é a que os menus mostram.
pub const FACTORY: &[(Command, HotKey)] = &[
    (Act(Action::Open), on(NONE, VK_RETURN)),
    (Act(Action::Reveal), on(CTRL, VK_RETURN)),
    (Act(Action::Cut), on(CTRL, VK_X)),
    (Act(Action::Copy), on(CTRL, VK_C)),
    (Act(Action::CopyPath), on(CTRL | SHIFT, VK_C)),
    (Act(Action::Rename), on(NONE, VK_F2)),
    (Act(Action::Delete), on(NONE, VK_DELETE)),
    (Act(Action::Erase), on(SHIFT, VK_DELETE)),
    (Act(Action::Properties), on(ALT, VK_RETURN)),
    (SelectAll, on(CTRL, VK_A)),
    (Only(None), on(CTRL, VK_1)),
    (Only(Some(Kind::Folder)), on(CTRL, VK_2)),
    (Only(Some(Kind::Document)), on(CTRL, VK_3)),
    (Only(Some(Kind::Picture)), on(CTRL, VK_4)),
    (Only(Some(Kind::Video)), on(CTRL, VK_5)),
    (Only(Some(Kind::Audio)), on(CTRL, VK_6)),
    (Only(Some(Kind::Archive)), on(CTRL, VK_7)),
    (Only(Some(Kind::Program)), on(CTRL, VK_8)),
    (Only(Some(Kind::Code)), on(CTRL, VK_9)),
    // Os números do Explorer.
    (As(Look::Details), on(CTRL | SHIFT, VK_6)),
    (As(Look::Medium), on(CTRL | SHIFT, VK_3)),
    (As(Look::Large), on(CTRL | SHIFT, VK_2)),
    (As(Look::Huge), on(CTRL | SHIFT, VK_1)),
    (Preview, on(CTRL | SHIFT, VK_P)),
    (Command::Taste(Taste::Folders), on(CTRL, VK_B)),
    (FullScreen, on(NONE, VK_F11)),
    // Com o Shift, para quem tem o + em cima do =, e os do teclado numérico.
    (Text(Zoom::Larger), on(CTRL, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL | SHIFT, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL, VK_ADD)),
    (Text(Zoom::Smaller), on(CTRL, VK_OEM_MINUS)),
    (Text(Zoom::Smaller), on(CTRL, VK_SUBTRACT)),
    (Text(Zoom::Normal), on(CTRL, VK_0)),
    (Text(Zoom::Normal), on(CTRL, VK_NUMPAD0)),
    // As do Everything, menos a da palavra inteira: lá ela é Ctrl+B, que aqui é do painel de pastas.
    (Compare(Manner::Case), on(CTRL, VK_I)),
    (Compare(Manner::Accents), on(CTRL, VK_M)),
    (Compare(Manner::Words), on(CTRL | SHIFT, VK_B)),
    (Compare(Manner::Path), on(CTRL, VK_U)),
    (Compare(Manner::Regex), on(CTRL, VK_R)),
    (Search, on(CTRL, VK_F)),
    (Latest, on(CTRL, VK_J)),
    (AddFavorite, on(CTRL, VK_D)),
    (Organize, on(CTRL | SHIFT, VK_D)),
    (Help, on(NONE, VK_F1)),
    (Options, on(CTRL, VK_P)),
    (Export, on(CTRL, VK_S)),
    (OpenList, on(CTRL, VK_O)),
    (Exit, on(ALT, VK_F4)),
    (NewWindow, on(CTRL, VK_N)),
    (Tab(Tabbing::New), on(CTRL, VK_T)),
    (Tab(Tabbing::Close), on(CTRL, VK_W)),
    (Tab(Tabbing::Close), on(CTRL, VK_F4)),
    (Tab(Tabbing::Reopen), on(CTRL | SHIFT, VK_T)),
    (Tab(Tabbing::Next), on(CTRL, VK_TAB)),
    (Tab(Tabbing::Previous), on(CTRL | SHIFT, VK_TAB)),
];

/// Pôr e tirar dos favoritos é o mesmo gesto, e por isso a mesma tecla.
fn main_of(command: Command) -> Command {
    match command {
        RemoveFavorite => AddFavorite,
        other => other,
    }
}

const NAME: &str = "Shortcuts";

/// As teclas que valem agora: as de fábrica, com o que a pessoa trocou por cima.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    /// Os comandos em que ela mexeu, cada um com todas as teclas que tem agora. Nenhuma quer dizer que ficou sem.
    changed: Vec<(Command, Vec<HotKey>)>,
    /// O que está guardado e esta versão não entende. Quem volta de uma versão mais nova não perde o que escolheu nela.
    unknown: Vec<String>,
}

impl Keys {
    pub fn load(key: &str) -> io::Result<Self> {
        let mut keys = Self::default();
        for line in lists::load(key, NAME)? {
            match read(&line) {
                Some((command, all)) => keys.set(command, all),
                None => keys.unknown.push(line),
            }
        }
        Ok(keys)
    }

    pub fn save(&self, key: &str) -> io::Result<()> {
        let changed = self.changed.iter().map(|(command, all)| {
            let codes: Vec<String> = all.iter().map(|key| key.code().to_string()).collect();
            format!("{command:?}\t{}", codes.join(","))
        });
        let lines: Vec<String> = changed.chain(self.unknown.iter().cloned()).collect();
        lists::save(key, NAME, &lines)
    }

    /// Todas as teclas de um comando. A primeira é a que os menus mostram.
    pub fn of(&self, command: Command) -> Vec<HotKey> {
        self.each(command).collect()
    }

    pub fn first(&self, command: Command) -> Option<HotKey> {
        self.each(command).next()
    }

    fn each(&self, command: Command) -> impl Iterator<Item = HotKey> {
        let command = main_of(command);
        let own = self.own(command);
        let factory = FACTORY
            .iter()
            .filter(move |row| row.0 == command && own.is_none())
            .map(|row| row.1)
            // Uma versão nova pode trazer de fábrica uma tecla que a pessoa já deu a outro comando.
            .filter(|key| !self.is_given(*key));
        own.into_iter().flatten().copied().chain(factory)
    }

    fn own(&self, command: Command) -> Option<&Vec<HotKey>> {
        let mut changed = self.changed.iter();
        changed.find(|row| row.0 == command).map(|row| &row.1)
    }

    fn is_given(&self, key: HotKey) -> bool {
        self.changed.iter().any(|row| row.1.contains(&key))
    }

    pub fn command_of(&self, key: HotKey) -> Option<Command> {
        let mut changed = self.changed.iter();
        if let Some(row) = changed.find(|row| row.1.contains(&key)) {
            return Some(row.0);
        }
        let row = FACTORY.iter().find(|row| row.1 == key)?;
        self.own(row.0).is_none().then_some(row.0)
    }

    pub fn is_changed(&self, command: Command) -> bool {
        self.own(main_of(command)).is_some()
    }

    pub fn has_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// O comando passa a ter estas teclas, e só estas.
    pub fn set(&mut self, command: Command, all: Vec<HotKey>) {
        let command = main_of(command);
        self.changed.retain(|row| row.0 != command);
        if all != factory(command) {
            self.changed.push((command, all));
        }
    }

    /// O comando passa a ter só esta tecla, que sai de quem a tinha.
    pub fn give(&mut self, command: Command, key: HotKey) {
        self.free(key, command);
        self.set(command, vec![key]);
    }

    /// O comando volta a ter as de fábrica, mesmo as que estavam com outros. Devolve quais eram eles.
    pub fn restore(&mut self, command: Command) -> Vec<Command> {
        let command = main_of(command);
        self.set(command, factory(command));
        let losers = factory(command).into_iter();
        losers.filter_map(|key| self.free(key, command)).collect()
    }

    /// Tira a tecla de quem a tiver, menos deste.
    fn free(&mut self, key: HotKey, except: Command) -> Option<Command> {
        let owner = self.command_of(key)?;
        if owner == main_of(except) {
            return None;
        }
        let rest = self.each(owner).filter(|other| *other != key).collect();
        self.set(owner, rest);
        Some(owner)
    }
}

fn factory(command: Command) -> Vec<HotKey> {
    let all = FACTORY.iter().filter(|row| row.0 == command);
    all.map(|row| row.1).collect()
}

/// Uma linha guardada: o nome do comando e os números das teclas. O nome é o que ele tem no código, e um teste impede que mude sem ninguém perceber.
fn read(line: &str) -> Option<(Command, Vec<HotKey>)> {
    let (name, codes) = line.split_once('\t')?;
    let command = menu::choosable().find(|command| format!("{command:?}") == name)?;
    let codes = codes.split(',').filter(|code| !code.is_empty());
    let keys = codes.map(|code| code.parse().ok().and_then(HotKey::unpack));
    // O registro é da pessoa, e pode ter qualquer coisa.
    let keys: Option<Vec<HotKey>> = keys.collect();
    let keys = keys.filter(|keys| keys.iter().all(|key| is_free(*key)))?;
    Some((command, keys))
}

/// Por que uma tecla não pode ser de um comando.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Sem Ctrl nem Alt, ela serve para escrever.
    Plain,
    /// Já tem um uso na janela que não depende da pessoa: as setas, o Tab, colar.
    Fixed,
    /// Neste teclado ela escreve isto, porque o AltGr é o mesmo que Ctrl+Alt.
    Types(String),
}

/// Se a tecla pode ser de um comando, neste teclado e com estes menus.
pub fn check(key: HotKey, t: &Text) -> Result<(), Refusal> {
    let is_alt = key.alt && !key.ctrl && !key.shift;
    // Alt com uma letra da barra abre aquele menu.
    let mut bar = t.bar.iter().filter_map(|title| {
        let (_, rest) = title.split_once('&')?;
        rest.chars()
            .next()
            .map(|c| c.to_ascii_uppercase() as VIRTUAL_KEY)
    });
    if !key.ctrl && !key.alt && is_typed(key.key) {
        return Err(Refusal::Plain);
    }
    if !is_free(key) || is_alt && bar.any(|letter| letter == key.key) {
        return Err(Refusal::Fixed);
    }
    key.types()
        .map_or(Ok(()), |typed| Err(Refusal::Types(typed)))
}

/// Se a tecla escreve alguma coisa em qualquer teclado: letras, números e sinais.
fn is_typed(key: VIRTUAL_KEY) -> bool {
    matches!(key, VK_SPACE | VK_0..=VK_9 | VK_A..=VK_Z | VK_NUMPAD0..=VK_DIVIDE)
        || matches!(key, VK_OEM_1..=VK_OEM_3 | VK_OEM_4..=VK_OEM_8 | VK_OEM_102)
        || matches!(key, VK_ABNT_C1 | VK_ABNT_C2)
}

/// Se a janela não usa a tecla para outra coisa. Vale em qualquer teclado e idioma, porque é também o que decide se uma guardada ainda serve.
fn is_free(key: HotKey) -> bool {
    let has_main = key.ctrl || key.alt;
    match key.key {
        VK_RETURN | VK_DELETE => true,
        VK_F1..=VK_F9 | VK_F11..=VK_F24 => true,
        // Sozinha ela vai para a barra de menus, e com Shift abre o menu do item.
        VK_F10 => has_main,
        VK_TAB => key.ctrl && !key.alt,
        // Alt com a de baixo mostra as últimas buscas. Sem o Alt, todas andam pela lista ou pelo texto.
        VK_DOWN => key.alt && key.ctrl,
        VK_UP | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => key.alt,
        // Na lista o espaço com Ctrl marca o item, e com Alt ele abre o menu da janela.
        VK_SPACE => false,
        other => is_typed(other) && has_main && !is_text(key, false, true),
    }
}

/// Se num campo de texto a tecla é do próprio texto: ali Delete apaga letras, e nunca arquivos, e Ctrl+C copia o que estiver marcado.
pub fn is_text(key: HotKey, has_marked: bool, is_empty: bool) -> bool {
    if key.alt {
        return false;
    }
    let is_ctrl = key.ctrl && !key.shift;
    match key.key {
        VK_DELETE | VK_BACK | VK_INSERT | VK_HOME | VK_END | VK_LEFT | VK_RIGHT => true,
        VK_X | VK_C if is_ctrl => has_marked,
        // Com o campo vazio não há letra para marcar.
        VK_A if is_ctrl => !is_empty,
        VK_V | VK_Z => is_ctrl,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::menu::is_listed;
    use super::*;
    use crate::lists::TestKey;

    const SAVED: &str = "Act(Open); Act(OpenWith); Act(Reveal); Act(Link); Act(Rename); Act(Delete); Act(Erase); \
        Act(Properties); Export; Options; Exit; Act(Cut); Act(Copy); Act(CopyTo); Act(MoveTo); \
        Act(CopyName); Act(CopyPath); SelectAll; Invert; As(Details); As(Medium); As(Large); As(Huge); \
        Preview; FilterBar; OnTop; Search; Only(None); Only(Some(Folder)); Only(Some(Document)); \
        Only(Some(Picture)); Only(Some(Video)); Only(Some(Audio)); Only(Some(Archive)); Only(Some(Program)); \
        Only(Some(Code)); Repeated; Help; Shortcuts; About; Sort(Name); Sort(Path); Sort(Kind); \
        Sort(Extension); Sort(Size); Sort(Modified); Descending(false); Descending(true); Show(Folder); \
        Show(Kind); Show(Size); Show(Modified); Limit(Size, 0); Limit(Size, 1); Limit(Size, 2); \
        Limit(Size, 3); Limit(Size, 4); Limit(Size, 5); Limit(Size, 6); Limit(Modified, 0); \
        Limit(Modified, 1); Limit(Modified, 2); Limit(Modified, 3); Limit(Modified, 4); Limit(Modified, 5); \
        Limit(Modified, 6); KeepHistory; Taste(Suggest); ClearHistory; AddFavorite; Organize; \
        Colors(Windows); Colors(Light); Colors(Dark); Text(Larger); Text(Smaller); Text(Normal); NewWindow; \
        Tab(New); Tab(Close); Tab(Reopen); Tab(Next); Tab(Previous); Taste(Icon); Taste(CloseToIcon); \
        Taste(Folders); FullScreen; Taste(MenuBar); Taste(Foot); Taste(Clear); Taste(Stripes); \
        Taste(HideAll); Taste(OneClick); Taste(OpenFolder); Units(Automatic); Units(Bytes); Units(Kilo); \
        Units(Mega); Latest; Drives; Compare(Case); Compare(Accents); Compare(Words); Compare(Path); \
        Compare(Regex); Sort(Created); Sort(Accessed); Sort(Seen); Sort(Attributes); Show(Created); \
        Show(Accessed); Show(Seen); Show(Attributes); Limit(Created, 0); Limit(Created, 1); \
        Limit(Created, 2); Limit(Created, 3); Limit(Created, 4); Limit(Created, 5); Limit(Created, 6); \
        Limit(Accessed, 0); Limit(Accessed, 1); Limit(Accessed, 2); Limit(Accessed, 3); Limit(Accessed, 4); \
        Limit(Accessed, 5); Limit(Accessed, 6); Limit(Seen, 0); Limit(Seen, 1); Limit(Seen, 2); \
        Limit(Seen, 3); Limit(Seen, 4); Limit(Seen, 5); Limit(Seen, 6); Limit(Attributes, 0); \
        Limit(Attributes, 1); Limit(Attributes, 2); Limit(Attributes, 3); Limit(Attributes, 4); \
        Limit(Attributes, 5); Limit(Attributes, 6); Act(Terminal); Act(Dates); Act(CopyFolder); Act(CopyStem); Act(CopyTable); Inside; \
        KeepRuns; ClearRuns; MoreColumns; InExplorer; InTerminal; OpenList; Web; StopExport";

    #[test]
    fn cada_tecla_tem_um_comando_so_e_todos_estao_nos_menus() {
        let keys = Keys::default();
        let command_of = |key| keys.command_of(key);
        let key_of = |command| keys.first(command);
        for (at, (command, key)) in FACTORY.iter().enumerate() {
            assert!(is_listed(*command), "{command:?}");
            let same = FACTORY.iter().position(|row| row.1 == *key);
            assert_eq!(same, Some(at), "{command:?}");
            assert_eq!(command_of(*key), Some(*command));
        }
        assert_eq!(command_of(on(CTRL | ALT, VK_C)), None);
        assert_eq!(key_of(RemoveFavorite), key_of(AddFavorite));
        assert_eq!(key_of(Invert), None);
    }

    const FREE: HotKey = on(CTRL | SHIFT, VK_N);
    const NEW: Command = Tab(Tabbing::New);
    const CLOSE: Command = Tab(Tabbing::Close);

    #[test]
    fn tecla_nova_vale_no_lugar_da_de_fabrica() {
        let mut keys = Keys::default();
        keys.give(CLOSE, FREE);
        assert_eq!(keys.of(CLOSE), [FREE]);
        assert_eq!(keys.command_of(FREE), Some(CLOSE));
        // As duas de fábrica deixam de valer, e não só a que aparecia no menu.
        assert_eq!(keys.command_of(on(CTRL, VK_W)), None);
        assert_eq!(keys.command_of(on(CTRL, VK_F4)), None);
        assert!(keys.is_changed(CLOSE) && !keys.is_changed(NEW));
        // Escolher de novo a de fábrica não é uma mudança.
        keys.set(CLOSE, factory(CLOSE));
        assert_eq!(keys, Keys::default());
    }

    #[test]
    fn tecla_passa_de_um_comando_para_o_outro_e_volta() {
        let (mut keys, taken) = (Keys::default(), on(CTRL, VK_W));
        keys.give(Invert, taken);
        assert_eq!(keys.command_of(taken), Some(Invert));
        // Quem perdeu uma continua com a outra.
        assert_eq!(keys.of(CLOSE), [on(CTRL, VK_F4)]);
        assert_eq!(keys.restore(CLOSE), [Invert]);
        assert_eq!(keys.of(CLOSE), factory(CLOSE));
        assert_eq!(keys.of(Invert), []);
        assert_eq!(keys, Keys::default());

        // Tirar a tecla de um comando deixa-a livre.
        keys.set(NEW, Vec::new());
        assert_eq!(keys.first(NEW), None);
        assert_eq!(keys.command_of(on(CTRL, VK_T)), None);
        assert!(keys.has_changed());
    }

    #[test]
    fn por_e_tirar_dos_favoritos_sao_o_mesmo_atalho() {
        let mut keys = Keys::default();
        keys.give(RemoveFavorite, FREE);
        assert_eq!(keys.first(AddFavorite), Some(FREE));
        assert_eq!(keys.command_of(FREE), Some(AddFavorite));
    }

    /// Uma versão nova pode dar de fábrica uma tecla que a pessoa já tinha posto em outro comando. A escolha dela vale mais.
    #[test]
    fn escolha_da_pessoa_vale_mais_que_a_de_fabrica() {
        let mut keys = Keys::default();
        keys.set(Invert, vec![on(CTRL, VK_T)]);
        assert_eq!(keys.command_of(on(CTRL, VK_T)), Some(Invert));
        assert_eq!(keys.first(NEW), None);
    }

    #[test]
    fn atalhos_vao_e_voltam_do_registro_e_o_que_nao_se_entende_fica() {
        let key = &TestKey::new("atalhos").0;
        assert_eq!(Keys::load(key).unwrap(), Keys::default());
        let mut keys = Keys::default();
        keys.give(Invert, on(CTRL, VK_W));
        keys.set(NEW, Vec::new());
        keys.save(key).unwrap();
        assert_eq!(Keys::load(key).unwrap(), keys);

        let mut lines = lists::load(key, NAME).unwrap();
        let odd = [
            "DoFuturo\t597",
            "Invert",
            "Exit\tum",
            // Uma letra sozinha tomaria o lugar de quem está digitando.
            "Exit\t65",
            "Exit\t4000000000",
        ];
        lines.extend(odd.map(String::from));
        lists::save(key, NAME, &lines).unwrap();
        let mut now = Keys::load(key).unwrap();
        assert_eq!(now.command_of(on(CTRL, VK_W)), Some(Invert));
        assert_eq!(now.command_of(on(NONE, VK_A)), None);
        assert_eq!(now.first(Exit), Some(on(ALT, VK_F4)));
        now.set(NEW, factory(NEW));
        now.save(key).unwrap();
        let left = lists::load(key, NAME).unwrap();
        assert!(odd.iter().all(|line| left.contains(&line.to_string())));

        Keys::default().save(key).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), [""; 0]);
    }

    /// Os nomes ficam guardados no registro de quem mudou um atalho. Trocar um deles no código faria a pessoa perder o que escolheu, então um que está aqui não sai nem muda.
    #[test]
    fn nomes_ja_guardados_continuam_valendo() {
        for name in SAVED.split("; ") {
            assert!(read(&format!("{name}\t")).is_some(), "{name}");
        }
    }

    #[test]
    fn so_se_escolhe_tecla_que_nao_escreve_nem_tem_uso_na_janela() {
        let t = &snout::text::BOTH[0];
        for key in [
            on(NONE, VK_F5),
            on(SHIFT, VK_F2),
            on(CTRL, VK_Q),
            on(CTRL | SHIFT, VK_OEM_PERIOD),
            on(CTRL, VK_NUMPAD5),
            on(ALT, VK_LEFT),
            on(CTRL | ALT, VK_DOWN),
            on(CTRL, VK_F10),
            on(ALT, VK_1),
        ] {
            assert_eq!(check(key, t), Ok(()), "{key:?}");
        }
        for key in [on(NONE, VK_A), on(SHIFT, VK_7), on(NONE, VK_OEM_COMMA)] {
            assert_eq!(check(key, t), Err(Refusal::Plain), "{key:?}");
        }
        for key in [
            on(CTRL, VK_V),
            on(CTRL, VK_Z),
            on(CTRL, VK_SPACE),
            on(NONE, VK_LEFT),
            on(CTRL, VK_LEFT),
            on(SHIFT, VK_DOWN),
            on(ALT, VK_DOWN),
            on(NONE, VK_TAB),
            on(NONE, VK_ESCAPE),
            on(SHIFT, VK_F10),
            on(NONE, VK_VOLUME_UP),
            // Alt+A abre o menu Arquivo.
            on(ALT, VK_A),
        ] {
            assert_eq!(check(key, t), Err(Refusal::Fixed), "{key:?}");
        }
        // As de fábrica passariam todas, senão não daria para pô-las de volta à mão.
        for (command, key) in FACTORY {
            assert_eq!(check(*key, t), Ok(()), "{command:?}");
        }
    }

    #[test]
    fn campo_de_texto_fica_com_as_teclas_dele() {
        for (key, has_marked, is_empty, expected) in [
            (on(NONE, VK_DELETE), false, false, true),
            (on(SHIFT, VK_DELETE), false, true, true),
            (on(CTRL, VK_C), true, false, true),
            (on(CTRL, VK_C), false, false, false),
            (on(CTRL | SHIFT, VK_C), true, false, false),
            (on(CTRL, VK_A), false, false, true),
            (on(CTRL, VK_A), false, true, false),
            (on(CTRL, VK_V), false, true, true),
            (on(NONE, VK_RETURN), true, false, false),
            (on(CTRL, VK_D), true, false, false),
            (on(ALT, VK_LEFT), false, false, false),
        ] {
            assert_eq!(is_text(key, has_marked, is_empty), expected, "{key:?}");
        }
    }
}
