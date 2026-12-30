//! O processo que lê os arquivos de uma busca, de verdade: o programa já compilado, com os ajudantes que ele abre.

use snout::process::Process;
use snout::protocol::{Reply, Row, read_message, write_message};
use snout::sieve::{Job, SIEVE, Told};

const PROGRAM: &str = env!("CARGO_BIN_EXE_snout");

/// O que a peneira diz de tudo o que recebeu. Com uma ordem pedida, vale a última lista que ela mandou.
fn sift(job: &Job, rows: Vec<Row>) -> Told {
    let mut talk = Process::talk(PROGRAM.as_ref(), SIEVE, false).unwrap();
    write_message(&mut talk.to, &job.encode()).unwrap();
    write_message(&mut talk.to, &Reply::Taken(rows).encode()).unwrap();
    drop(talk.to);
    let mut all = Told::default();
    while let Some(raw) = read_message(&mut talk.from, 1 << 20).unwrap() {
        let told = Told::decode(&raw).unwrap();
        all.seen += told.seen;
        all.unread += told.unread;
        if told.is_ranked {
            all.places = told.places;
        } else {
            all.places.extend(told.places);
        }
    }
    all
}

/// Os leitores de fotos e de músicas trazem bibliotecas de outros programas, e por isso também ficam no ajudante, que mesmo sem poder escrever nada precisa conseguir usá-los.
#[test]
fn peneira_filtra_e_ordena_pelo_que_o_arquivo_diz_de_si() {
    let folder = std::env::temp_dir().join(format!("snout-diz-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let photo = std::fs::read(format!("{samples}foto.jpg")).unwrap();
    let sound = std::fs::read(format!("{samples}som.wav")).unwrap();
    let files: [(&str, &[u8]); 4] = [
        ("nota.txt", b"abc"),
        ("foto.jpg", &photo),
        ("som.wav", &sound),
        ("falsa.jpg", b"isto nao e uma foto"),
    ];
    let row = |(name, data): &(&str, &[u8])| {
        std::fs::write(folder.join(name), data).unwrap();
        Row {
            name: name.as_bytes().to_vec(),
            folder: folder.to_str().unwrap().into(),
            size: data.len() as u64,
            ..Default::default()
        }
    };
    let rows: Vec<Row> = files.iter().map(row).collect();
    let ask = |text: &str, order: Option<(&str, bool)>| {
        let job = Job {
            text: text.into(),
            order: order.map(|(field, is_descending)| (field.into(), is_descending)),
            ..Default::default()
        };
        let mut told = sift(&job, rows.clone());
        assert_eq!(told.seen, 4, "{text}");
        if job.order.is_none() {
            told.places.sort_unstable();
        }
        told.places
    };
    assert_eq!(ask("width:48", None), [1]);
    assert_eq!(ask("largura:>48", None), [0u32; 0]);
    assert_eq!(ask("duração:<1s", None), [2]);
    assert_eq!(ask("câmera:focinho", None), [1]);
    let md5 = "md5:900150983cd24fb0d6963f7d28e17f72";
    assert_eq!(ask(md5, None), [0]);
    assert_eq!(ask(&format!("{md5}|width:<50"), None), [0, 1]);
    // Quem não tem a propriedade fica no fim nos dois sentidos, na ordem em que veio.
    let width = "System.Image.HorizontalSize";
    assert_eq!(ask("", Some((width, false))), [1, 0, 2, 3]);
    assert_eq!(ask("", Some((width, true))), [1, 0, 2, 3]);
    let mut by_sum = ask("", Some(("Snout.MD5", false)));
    let up = by_sum.clone();
    by_sum.reverse();
    assert_eq!(ask("", Some(("Snout.MD5", true))), by_sum);
    assert_eq!(up.len(), 4);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A peneira lê os arquivos com a permissão da pessoa. O PDF e o RTF passam pelos leitores do sistema, num ajudante que ela mesma abre e que não pode escrever nada.
#[test]
fn peneira_acha_o_texto_dentro_dos_documentos() {
    let folder = std::env::temp_dir().join(format!("snout-dentro-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let page = std::fs::read(format!("{samples}texto.pdf")).unwrap();
    let letter = std::fs::read(format!("{samples}carta.docx")).unwrap();
    let files: [(&str, &[u8]); 6] = [
        ("contrato.pdf", &page),
        ("estragado.pdf", b"%PDF-1.4 contrato de aluguel"),
        (
            "contrato.rtf",
            br"{\rtf1\ansi Contrato de {\b aluguel}\par}",
        ),
        ("carta.docx", &letter),
        ("contrato.txt", "o CONTRATO de Aluguél".as_bytes()),
        ("outro.txt", b"nada"),
    ];
    let row = |(name, data): &(&str, &[u8])| {
        std::fs::write(folder.join(name), data).unwrap();
        Row {
            name: name.as_bytes().to_vec(),
            folder: folder.to_str().unwrap().into(),
            ..Default::default()
        }
    };
    let rows: Vec<Row> = files.iter().map(row).collect();
    let mut all = sift(
        &Job {
            text: "content:\"contrato de aluguel\"|content:atenciosamente".into(),
            ..Default::default()
        },
        rows,
    );
    all.places.sort_unstable();
    // O estragado o Windows não abre como PDF, e aí ele é lido como o texto que é. No Linux ele conta como um que não deu para ler, e o outro PDF também, se faltar o programa que os lê.
    let wanted = if cfg!(windows) {
        (6, 0, vec![0, 1, 2, 3, 4])
    } else if all.unread == 2 {
        eprintln!("sem bubblewrap ou pdftotext neste computador");
        (6, 2, vec![2, 3, 4])
    } else {
        (6, 1, vec![0, 2, 3, 4])
    };
    assert_eq!((all.seen, all.unread, all.places), wanted);
    std::fs::remove_dir_all(&folder).unwrap();
}
