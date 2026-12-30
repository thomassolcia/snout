use super::*;
use crate::slash::SLASH;

fn way(path: &str) -> Vec<u8> {
    path.replace('/', &SLASH.to_string()).into_bytes()
}

/// As mudanças, da mais antiga para a mais nova, como quem vê tudo as recebe.
fn told(diary: &Diary) -> Vec<String> {
    let text = |raw: &[u8]| String::from_utf8(raw.to_vec()).unwrap().replace(SLASH, "/");
    let news = diary.latest().tell("", &[], usize::MAX, |_| true);
    let line = |news: &crate::changes::News| {
        let old = news.before.iter();
        let old = old.map(|(name, folder)| format!(" < {}:{}", text(folder), text(name)));
        let now = format!(
            "{:?} {}:{}",
            news.event,
            text(&news.folder),
            text(&news.name)
        );
        now + &old.collect::<String>()
    };
    news.iter().rev().map(line).collect()
}

/// Escreve o que acontece como quem conta uma história.
#[derive(Default)]
struct Story {
    diary: Diary,
    now: u32,
}

impl Story {
    fn new() -> Self {
        Self {
            diary: Diary::default(),
            now: 1_000,
        }
    }

    fn wait(&mut self, seconds: u32) -> &mut Self {
        self.now += seconds;
        self
    }

    fn born(&mut self, path: &str) -> &mut Self {
        self.diary.born(item(path, self.now), self.now);
        self
    }

    fn gone(&mut self, path: &str) -> &mut Self {
        self.diary.gone(item(path, self.now), self.now);
        self
    }

    fn moved(&mut self, from: &str, to: &str) -> &mut Self {
        let ((from, is_dir), (to, _)) = (split(from), split(to));
        self.diary.moved(&from, &to, is_dir, self.now);
        self
    }

    fn is(&mut self, wanted: &[&str]) -> &mut Self {
        assert_eq!(told(&self.diary), wanted);
        self
    }
}

/// Um caminho que acaba em barra é de uma pasta.
fn split(path: &str) -> (Vec<u8>, bool) {
    let bare = path.strip_suffix('/');
    (way(bare.unwrap_or(path)), bare.is_some())
}

fn item(path: &str, created: u32) -> Item {
    let (path, is_dir) = split(path);
    Item {
        path,
        is_dir,
        created,
    }
}

#[test]
fn cada_mudanca_e_contada_como_foi() {
    Story::new()
        .born("/casa/nota.txt")
        .wait(100)
        .moved("/casa/nota.txt", "/casa/carta.txt")
        .wait(100)
        .moved("/casa/carta.txt", "/casa/velhas/carta.txt")
        .wait(100)
        .gone("/casa/velhas/carta.txt")
        .born("/na-raiz")
        .is(&[
            "Created /casa:nota.txt",
            "Renamed /casa:carta.txt < /casa:nota.txt",
            "Moved /casa/velhas:carta.txt < /casa:carta.txt",
            "Deleted /casa/velhas:carta.txt",
            "Created /:na-raiz",
        ]);
}

#[test]
fn temporario_nao_deixa_nada() {
    Story::new()
        .born("/casa/~$nota")
        .wait(59)
        .gone("/casa/~$nota")
        .is(&[]);
    Story::new()
        .born("/casa/nota")
        .wait(61)
        .gone("/casa/nota")
        .is(&["Created /casa:nota", "Deleted /casa:nota"]);
    // Um download só tem o nome dele quando termina.
    Story::new()
        .born("/casa/.pedaco")
        .wait(3)
        .moved("/casa/.pedaco", "/casa/foto.jpg.part")
        .wait(20)
        .moved("/casa/foto.jpg.part", "/casa/foto.jpg")
        .is(&["Created /casa:foto.jpg"])
        .wait(20)
        .gone("/casa/foto.jpg")
        .is(&[]);
}

/// Os três jeitos de um programa salvar sem estragar o original se faltar luz no meio.
#[test]
fn salvar_nao_e_mudanca() {
    // O original sai do lugar, o novo entra e o antigo é apagado.
    Story::new()
        .moved("/casa/nota", "/casa/nota~")
        .born("/casa/nota")
        .is(&[])
        .wait(1)
        .gone("/casa/nota~")
        .is(&[])
        // Daqui em diante o novo é o original.
        .wait(1)
        .gone("/casa/nota")
        .is(&["Deleted /casa:nota"]);
    // O novo é gravado ao lado, o original é apagado e o novo passa para o lugar dele.
    Story::new()
        .born("/casa/nota.tmp")
        .gone("/casa/nota")
        .moved("/casa/nota.tmp", "/casa/nota")
        .is(&[]);
    // O novo é posto por cima.
    let mut story = Story::new();
    story.born("/casa/nota.tmp");
    story.diary.start_pair();
    story.gone("/casa/nota.tmp");
    story.diary.turn_pair();
    assert!(story.diary.is_half());
    let there = item("/casa/nota", story.now);
    story.diary.end_pair(Some(there), story.now);
    story.is(&[]);
    // Quem apaga e só depois faz outro com o mesmo nome não está salvando.
    Story::new()
        .gone("/casa/nota")
        .wait(6)
        .born("/casa/nota")
        .is(&["Deleted /casa:nota", "Created /casa:nota"]);
}

/// Às vezes o disco já mudou de novo quando o aviso é lido, e os dois lados aparecem separados.
#[test]
fn dois_lados_separados_sao_uma_mudanca_so() {
    let mut story = Story::new();
    let mut pair = |from: Option<&str>, to: Option<&str>, there: Option<&str>| {
        story.diary = Diary::default();
        story.diary.start_pair();
        from.into_iter().for_each(|path| _ = story.gone(path));
        story.diary.turn_pair();
        to.into_iter().for_each(|path| _ = story.born(path));
        let there = there.map(|path| item(path, story.now));
        story.diary.end_pair(there, story.now);
        told(&story.diary)
    };
    let (a, b) = (Some("/casa/a"), Some("/casa/b"));
    let renamed = "Renamed /casa:b < /casa:a";
    assert_eq!(pair(a, b, None), [renamed]);
    // Tomou o lugar de outro.
    assert_eq!(pair(a, None, b), [renamed]);
    assert_eq!(pair(a, None, None), ["Deleted /casa:a"]);
    assert_eq!(pair(None, b, None), ["Created /casa:b"]);
    assert_eq!(pair(None, None, None), [""; 0]);
    // Outro já ocupou o nome que ficou vago, e quem está no destino é um terceiro.
    let mut story = Story::new();
    story.diary.start_pair();
    story.gone("/casa/a").wait(1).born("/casa/a");
    story.diary.turn_pair();
    story.born("/casa/b/");
    assert!(story.diary.is_half());
    story.diary.end_pair(None, story.now);
    story.is(&["Created /casa:b"]);
    let mut story = Story::new();
    story.diary.start_pair();
    story.gone("/casa/a").born("/casa/a");
    story.diary.turn_pair();
    story.born("/casa/b");
    story.diary.end_pair(None, story.now);
    // É o mesmo que salvar com uma cópia do original ao lado.
    story.is(&[]);
    // A pasta de destino acabou de nascer e só depois é lida. O que havia nela já foi contado.
    let mut story = Story::new();
    story
        .moved("/casa/a", "/casa/nova/a")
        .wait(2)
        .born("/casa/nova/a")
        .is(&["Moved /casa/nova:a < /casa:a"]);
}

#[test]
fn pasta_que_muda_leva_o_que_se_sabe_dela() {
    let mut story = Story::new();
    story
        .born("/casa/2024/junho.txt")
        .born("/casa/20/outro.txt")
        .wait(100)
        .moved("/casa/2024/", "/arquivo/2024/")
        .is(&[
            "Created /arquivo/2024:junho.txt",
            "Created /casa/20:outro.txt",
            "Moved /arquivo:2024 < /casa:2024",
        ])
        .wait(100)
        .moved("/arquivo/2024/junho.txt", "/casa/junho.txt")
        .wait(100)
        .gone("/arquivo/2024/")
        // Quem saiu dela a tempo continua, sem dizer de onde veio.
        .is(&[
            "Created /casa/20:outro.txt",
            "Moved /arquivo:2024 < /casa:2024",
            "Created /casa:junho.txt",
            "Deleted /arquivo:2024",
        ]);
}

#[test]
fn programas_nao_tomam_o_lugar_da_pessoa() {
    let mut story = Story::new();
    story.born("/casa/ana/foto.jpg");
    for at in 0..5_000 {
        story.wait(1).born(&format!("/var/log/{at}"));
        story.born(&format!("/casa/ana/.cache/{at}"));
    }
    let diary = &story.diary;
    assert_eq!((diary.all.len(), diary.busy), (1 + MOST_BUSY, MOST_BUSY));
    assert_eq!(told(diary)[0], "Created /casa/ana:foto.jpg");
    for at in 0..5_000 {
        story.wait(1).born(&format!("/casa/ana/{at}"));
    }
    let diary = &story.diary;
    assert_eq!((diary.all.len(), diary.busy), (MOST, 0));
    assert_eq!(told(diary).last().unwrap(), "Created /casa/ana:4999");
}

/// Quando ninguém pergunta nada o serviço dorme alguns segundos, e lê os avisos todos juntos. A hora de quem nasceu vem do disco, e a de quem saiu é a da leitura.
#[test]
fn ordem_e_a_dos_avisos_mesmo_com_o_servico_atrasado() {
    let mut story = Story::new();
    let now = story.now;
    story.diary.gone(item("/casa/velho", 0), now);
    story.diary.born(item("/casa/novo", now - 4), now);
    story
        .diary
        .moved(&way("/casa/x"), &way("/casa/y"), false, now);
    story.is(&[
        "Deleted /casa:velho",
        "Created /casa:novo",
        "Renamed /casa:y < /casa:x",
    ]);
}

#[test]
#[cfg(any(unix, snout_unix))]
fn lixeira_tem_as_palavras_dela() {
    let trash = "/casa/ana/.local/share/Trash";
    let mut story = Story::new();
    story
        .moved("/casa/ana/nota", &format!("{trash}/files/nota"))
        .born(&format!("{trash}/info/nota.trashinfo"))
        .is(&["Trashed /casa/ana:nota"])
        .wait(100)
        .moved(&format!("{trash}/files/nota"), "/casa/ana/nota")
        .gone(&format!("{trash}/info/nota.trashinfo"))
        .is(&["Trashed /casa/ana:nota", "Restored /casa/ana:nota"]);
    assert_eq!(story.diary.all.len(), 2, "o bilhete ocupou lugar");
}

#[test]
fn diario_vai_para_o_disco_e_volta() {
    let mut story = Story::new();
    story
        .born("/casa/ação.txt")
        .born("/casa/pasta/")
        .born("/solto")
        .wait(100)
        .moved("/casa/ação.txt", "/outra/ação.txt")
        .moved("/casa/nota", "/casa/nota~")
        .born("/casa/nota")
        .gone("/outra/x");
    let created = |folder: &[u8]| Some(folder.len() as u32);
    let raw = story.diary.write(created);
    let back = Diary::read(&raw, created).unwrap();
    assert_eq!(back.all, story.diary.all);
    assert_eq!(back.busy, story.diary.busy);
    // Uma das pastas agora é outra, e o que havia nela não se conta.
    let other = way("/outra");
    let changed = |folder: &[u8]| {
        Some(if folder == other {
            1
        } else {
            folder.len() as u32
        })
    };
    let part = Diary::read(&raw, changed).unwrap();
    assert_eq!(
        told(&part),
        [
            "Created /casa:ação.txt",
            "Created /casa:pasta",
            "Created /:solto",
            "Deleted /casa:ação.txt",
        ]
    );
    assert!(told(&Diary::read(&raw, |_| None).unwrap()).is_empty());
    // Um arquivo cortado ou estragado não derruba o serviço.
    for end in 0..raw.len() {
        _ = Diary::read(&raw[..end], created);
    }
    for at in START.len()..raw.len() {
        let mut bad = raw.clone();
        bad[at] ^= 0xFF;
        _ = Diary::read(&bad, created);
    }
    assert!(Diary::read(b"", created).is_none());
}
