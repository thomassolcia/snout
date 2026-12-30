//! The process that reads the files of a search, for real: the already compiled program, with the helpers it opens.

use snout::process::Process;
use snout::protocol::{Reply, Row, read_message, write_message};
use snout::sieve::{Job, SIEVE, Told};

const PROGRAM: &str = env!("CARGO_BIN_EXE_snout");

/// What the sieve says of everything it received. With an order requested, the last list it sent counts.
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

/// The photo and music readers bring libraries from other programs, and so they also stay in the helper, which even without being able to write anything needs to manage to use them.
#[test]
fn sieve_filters_and_sorts_by_what_file_says_of_itself() {
    let folder = std::env::temp_dir().join(format!("snout-diz-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let photo = std::fs::read(format!("{samples}photo.jpg")).unwrap();
    let sound = std::fs::read(format!("{samples}sound.wav")).unwrap();
    let files: [(&str, &[u8]); 4] = [
        ("nota.txt", b"abc"),
        ("photo.jpg", &photo),
        ("sound.wav", &sound),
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
    // What doesn't have the property goes to the end in both directions, in the order it came.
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

/// The sieve reads the files with the user's permission. PDF and RTF go through the system readers, in a helper that it opens itself and that can't write anything.
#[test]
fn sieve_finds_the_text_inside_documents() {
    let folder = std::env::temp_dir().join(format!("snout-dentro-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let page = std::fs::read(format!("{samples}text.pdf")).unwrap();
    let letter = std::fs::read(format!("{samples}letter.docx")).unwrap();
    let files: [(&str, &[u8]); 6] = [
        ("contrato.pdf", &page),
        ("estragado.pdf", b"%PDF-1.4 contrato de aluguel"),
        (
            "contrato.rtf",
            br"{\rtf1\ansi Contrato de {\b aluguel}\par}",
        ),
        ("letter.docx", &letter),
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
    // Windows doesn't open the damaged one as a PDF, and then it is read as the text it is. On Linux it counts as one that couldn't be read, and so does the other PDF, if the program that reads them is missing.
    let wanted = if cfg!(windows) {
        (6, 0, vec![0, 1, 2, 3, 4])
    } else if all.unread == 2 {
        eprintln!("no bubblewrap or pdftotext on this computer");
        (6, 2, vec![2, 3, 4])
    } else {
        (6, 1, vec![0, 2, 3, 4])
    };
    assert_eq!((all.seen, all.unread, all.places), wanted);
    std::fs::remove_dir_all(&folder).unwrap();
}
