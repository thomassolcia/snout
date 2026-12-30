//! A tela do que mudou por último, do atalho até o que se faz com cada linha. Quem responde pelo serviço é o próprio teste.

use super::super::super::form::Purpose;
use super::super::super::panel::Place;
use super::super::latest::Question;
use super::super::tree::Role;
use super::*;
use snout::changes::{Event, HIDDEN, News as Told};
use snout::protocol::MAX_NEWS;

const J: u32 = 36;
const F5: u32 = 63;
const TEN: u32 = 1_760_000_000;

fn told(event: Event, folder: &str, name: &str) -> Told {
    Told {
        event,
        is_dir: false,
        time: TEN,
        name: name.into(),
        folder: folder.into(),
        before: None,
    }
}

fn few() -> Vec<Told> {
    let mut moved = told(Event::Moved, "/casa/ana", "nota #1.txt");
    moved.before = Some(("nota #1.txt".into(), "".into()));
    let mut renamed = told(Event::Renamed, "", "novo");
    renamed.before = Some(("velho*".into(), "".into()));
    vec![
        told(Event::Created, "/casa/ana", "carta.txt"),
        moved,
        renamed,
    ]
}

fn form(stage: &Stage) -> &super::super::super::form::Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

/// As perguntas feitas desde a última vez.
fn asked(stage: &mut Stage) -> Vec<Question> {
    let all = stage.wishes().into_iter();
    all.filter_map(|wish| match wish {
        Wish::Latest(ask) => Some(ask),
        _ => None,
    })
    .collect()
}

fn answer(stage: &mut Stage, news: Option<Vec<Told>>) {
    let serial = stage.window.latest;
    stage.hear(News::Latest(serial, news));
    stage.draw();
}

fn place(stage: &Stage) -> Option<Place> {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed())
}

fn open(name: &str) -> Stage {
    let mut stage = Stage::new(name, 3);
    stage.with(key::CTRL, J);
    stage.draw();
    stage
}

#[test]
fn atalho_abre_e_pergunta_sem_as_pastas_do_sistema() {
    let mut stage = Stage::new("mudou-abre", 3);
    stage.window.without = vec!["/casa/ana/antigo".to_owned()];
    stage.with(key::CTRL, J);
    let t = text();
    assert_eq!(form(&stage).title, t.latest_title);
    assert_eq!(form(&stage).list.empty, t.latest_reading_here);
    assert!(matches!(place(&stage), Some(Place::Input(0))));
    let ask = asked(&mut stage);
    assert_eq!(ask.len(), 1);
    assert_eq!(ask[0].words, "");
    for folder in ["/casa/ana/antigo", "/usr", "/var", "/tmp", HIDDEN] {
        assert!(ask[0].without.iter().any(|one| one == folder), "{folder}");
    }
    // Com a caixa marcada só fica de fora o que a pessoa mesma tirou da busca.
    stage.draw();
    let panel = stage.window.panel.as_ref().unwrap();
    let area = panel.buttons().find(|one| one.label == t.latest_all_here);
    let area = area.unwrap().area;
    stage.click(area);
    let ask = asked(&mut stage);
    assert_eq!(ask.len(), 1);
    assert_eq!(ask[0].without, ["/casa/ana/antigo"]);
}

#[test]
fn linhas_dizem_o_que_houve_onde_e_quando() {
    let mut stage = open("mudou-linhas");
    answer(&mut stage, Some(few()));
    let (t, items) = (text(), &form(&stage).list.items);
    let lines: Vec<_> = items
        .iter()
        .map(|one| (&one.name[..], &one.more[..]))
        .collect();
    let fill = |line: &str, old: &str, now: &str| line.replace('*', old).replace('#', now);
    assert_eq!(
        lines,
        [
            ("carta.txt", "/casa/ana"),
            ("nota #1.txt", &fill(t.latest_moved, "/", "/casa/ana")[..]),
            (
                "novo",
                &t.latest_renamed.replace('#', "/").replace('*', "velho*")[..]
            ),
        ]
    );
    let when = line::date(TEN);
    let events = [Event::Created, Event::Moved, Event::Renamed];
    for (item, event) in items.iter().zip(events) {
        let edges = Some((t.latest_events[event as usize], when.clone()));
        assert_eq!(item.edges, edges);
    }
    let foot = &form(&stage).news.0;
    assert!(foot.starts_with(&t.latest_many.replace('*', "3")), "{foot}");
    assert!(foot.ends_with(t.latest_keys), "{foot}");
    // Quem ouve a janela ouve a linha inteira.
    let tree = stage.window.tree();
    let line = format!("{}, carta.txt, /casa/ana, {when}", t.latest_events[0]);
    let row = tree.nodes.iter().find(|node| node.name == line).unwrap();
    assert_eq!((row.role, row.place), (Role::Row, Some((1, 3))));
}

#[test]
fn rodape_diz_quando_ha_mais_do_que_cabe() {
    let mut stage = open("mudou-muitas");
    let one = told(Event::Created, "/casa", "x");
    answer(&mut stage, Some(vec![one; MAX_NEWS as usize]));
    let most = text()
        .latest_most
        .replace('*', &line::number(MAX_NEWS.into()));
    assert!(form(&stage).news.0.starts_with(&most));
}

#[test]
fn so_pergunta_de_novo_quando_as_palavras_mudam() {
    let mut stage = open("mudou-palavras");
    asked(&mut stage);
    answer(&mut stage, Some(few()));
    stage.hear(News::Pasted("carta".to_owned()));
    // Quem ainda escreve não pergunta nada, e a lista de antes continua à vista.
    assert_eq!(asked(&mut stage), []);
    assert!(stage.window.recheck.is_some() && stage.window.rest().is_some());
    assert_eq!(form(&stage).list.items.len(), 3);
    stage.window.recheck = Some(Instant::now());
    stage.window.tick(false);
    let ask = asked(&mut stage);
    assert_eq!(ask.len(), 1);
    assert_eq!(ask[0].words, "carta");
    assert!(stage.window.recheck.is_none());
    stage.key(key::LEFT);
    assert!(stage.window.recheck.is_none(), "o cursor só andou");
    // A resposta de uma pergunta velha não vale mais.
    let old = stage.window.latest - 1;
    stage.hear(News::Latest(old, Some(Vec::new())));
    assert_eq!(form(&stage).list.items.len(), 3);
    answer(&mut stage, Some(few()[..1].to_vec()));
    assert_eq!(form(&stage).list.items.len(), 1);
    assert!(form(&stage).news.0.starts_with(text().latest_one));
    // E a busca da janela não tem nada com isso.
    assert_eq!(stage.window.field.text, "");
}

#[test]
fn teclado_vai_do_campo_para_a_lista_e_copia_o_caminho() {
    let mut stage = open("mudou-teclas");
    // Sem nada na lista, o teclado não sai do campo.
    stage.key(key::ENTER);
    assert!(matches!(place(&stage), Some(Place::Input(0))));
    answer(&mut stage, Some(few()));
    stage.key(key::DOWN);
    assert_eq!(
        (place(&stage), form(&stage).list.at),
        (Some(Place::List), Some(0))
    );
    stage.key(key::DOWN);
    assert_eq!(form(&stage).list.at, Some(1));
    asked(&mut stage);
    stage.with(key::CTRL, key::C);
    let copied: Vec<_> = stage.wishes().into_iter().collect();
    let [Wish::Copy(clip)] = &copied[..] else {
        panic!("{}", copied.len());
    };
    assert_eq!(clip.text, "/casa/ana/nota #1.txt");
    stage.key(F5);
    assert_eq!(asked(&mut stage).len(), 1);
    // Se a lista fica vazia, o teclado volta para o campo.
    answer(&mut stage, Some(Vec::new()));
    assert!(matches!(place(&stage), Some(Place::Input(0))));
    assert_eq!(form(&stage).list.empty, text().latest_none);
    assert_eq!(form(&stage).news.0, "");
    stage.key(F5);
    answer(&mut stage, None);
    assert_eq!(form(&stage).list.empty, text().offline);
}

#[test]
fn enter_mostra_na_pasta_e_a_tela_continua() {
    let room = super::super::super::trash::tests::Room::new("mudou-mostra");
    room.put("casa/aqui.txt", "x");
    let folder = room.0.join("casa").to_string_lossy().into_owned();
    let mut stage = open("mudou-mostra");
    let gone = told(Event::Deleted, "/snout/nada/disto", "existe.txt");
    answer(
        &mut stage,
        Some(vec![gone, told(Event::Created, &folder, "aqui.txt")]),
    );
    stage.key(key::ENTER);
    stage.key(key::ENTER);
    // Nem o item nem a pasta: só dá para dizer.
    assert_eq!(form(&stage).news, (text().latest_gone.to_owned(), true));
    // E se nenhum programa abrir a pasta, o aviso não fica escondido atrás da tela.
    stage.hear(News::Unopened("casa".to_owned()));
    let line = text().unopened.replace('*', "casa");
    assert_eq!(form(&stage).news, (line, true));
    // Um que existe é mostrado, e a tela fica para o próximo.
    let (post, news) = Post::new().unwrap();
    stage.window.post = post;
    let lines = stage.window.panel.as_ref().unwrap().list_lines();
    stage.click(lines[1].1);
    assert_eq!(form(&stage).list.at, Some(1));
    assert!(stage.window.panel.is_some());
    drop(news);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    // Uma resposta que chega depois não reabre nada.
    let serial = stage.window.latest;
    stage.hear(News::Latest(serial, Some(few())));
    assert!(stage.window.panel.is_none());
}

#[test]
fn tela_cabe_na_menor_janela_e_nada_se_encosta() {
    let mut stage = open("mudou-menor");
    for (wide, high) in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
        stage.hear(News::Size(0, wide, high));
        answer(&mut stage, Some(few()));
        let panel = stage.window.panel.as_ref().unwrap();
        assert!(panel.area.x >= 0 && panel.area.right() <= wide);
        assert!(panel.area.y >= 0 && panel.area.below() <= high);
        assert!(form(&stage).list.room >= 3);
        let areas: Vec<_> = panel.buttons().map(|one| one.area).collect();
        for pair in areas.windows(2).take(2) {
            assert!(pair[0].below() <= pair[1].y, "{pair:?}");
        }
    }
    assert!(matches!(form(&stage).purpose, Purpose::Latest { .. }));
    assert_eq!(form(&stage).list.room, 12);
}
