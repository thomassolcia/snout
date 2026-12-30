//! O que muda no Linux ao ler o texto de um arquivo.
//!
//! RTF e e-mails são lidos aqui mesmo. Um PDF é bem mais complicado, e quem o lê é o `pdftotext`, do poppler, na mesma caixa das miniaturas. Os documentos antigos do Office não têm um leitor que se possa esperar encontrar no computador, então eles são olhados por fora: se o texto aparece, ele está lá, e se não aparece não dá para dizer nada.

use super::mail::Mail;
use super::rich::Rich;
use super::*;
use crate::linux::cage;
use std::fs::Metadata;
use std::os::unix::fs::OpenOptionsExt;

pub const FOREIGN: [&[u8]; 14] = [
    b"pdf", b"rtf", b"doc", b"dot", b"xls", b"xlt", b"xla", b"ppt", b"pps", b"pot", b"msg", b"eml",
    b"mht", b"mhtml",
];

/// Um que está só na nuvem é igual aos outros para quem olha de fora.
pub fn is_here(_: &Metadata) -> bool {
    true
}

/// Um atalho, um cano e um aparelho não têm texto. Abrir um cano ficaria esperando alguém escrever nele.
pub fn has_inside(about: &Metadata) -> bool {
    about.is_file() && about.len() > 0
}

/// Só o PDF depende de um programa que pode faltar no computador.
pub fn can_read(path: &Path) -> bool {
    ending(path) != b"pdf" || cage::is_here() && cage::program("pdftotext").is_some()
}

pub fn open(path: &Path) -> io::Result<File> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
    let open = |flags| File::options().read(true).custom_flags(flags).open(path);
    // Procurar não é abrir: a data do último acesso só muda quando a pessoa abre. O sistema só deixa pedir isso ao dono do arquivo.
    let file = open(flags | libc::O_NOATIME).or_else(|_| open(flags))?;
    // Outro pode ter tomado o lugar dele depois da primeira olhada.
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

/// As letras de 0x80 a 0x9F no alfabeto antigo do Windows. As outras têm o mesmo número em Unicode.
const OLD: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

/// Texto num alfabeto em que cada letra é um byte. Quase sempre ele veio de um Windows, e o do Windows em português, inglês e outras línguas da Europa também lê o Latin-1.
pub fn widen(raw: &[u8], units: &mut Vec<u16>) {
    units.extend(raw.iter().map(|byte| match byte {
        0x80..=0x9F => OLD[usize::from(byte - 0x80)],
        _ => u16::from(*byte),
    }));
}

/// O texto do documento, por quem conhece este tipo.
pub fn filtered(path: &Path, ending: &[u8], hunt: &mut Hunt) -> io::Result<()> {
    match ending {
        b"pdf" => page(path, hunt),
        b"rtf" => {
            let mut rich = Rich::default();
            read(path, |piece, out| rich.see(piece, out), hunt)
        }
        b"eml" | b"mht" | b"mhtml" => {
            let mut mail = Mail::default();
            read(path, |piece, out| mail.see(piece, out), hunt)?;
            let mut text = Vec::new();
            mail.end(&mut text);
            hunt.see(&text);
            Ok(())
        }
        _ => rough(path, hunt),
    }
}

fn read(path: &Path, mut turn: impl FnMut(&[u8], &mut Vec<u8>), hunt: &mut Hunt) -> io::Result<()> {
    let mut file = open(path)?;
    let (mut piece, mut text) = (vec![0; PIECE], Vec::new());
    loop {
        let len = file.read(&mut piece)?;
        if len == 0 {
            return Ok(());
        }
        text.clear();
        turn(&piece[..len], &mut text);
        if !hunt.see(&text) {
            return Ok(());
        }
    }
}

/// As linhas de um PDF são as que couberam na página, e um texto pode estar partido entre duas delas. Por isso ele é procurado também com tudo numa linha só.
fn page(path: &Path, hunt: &mut Hunt) -> io::Result<()> {
    let mut flow = hunt.flat();
    cage::read(
        "pdftotext",
        &["-q", "-enc", "UTF-8", cage::INSIDE, "-"],
        path,
        |piece| {
            hunt.see(piece);
            let line: Vec<u8> = piece
                .iter()
                .map(|b| if b"\r\n\x0C".contains(b) { b' ' } else { *b })
                .collect();
            flow.see(&line);
            hunt.join(&flow);
            !hunt.is_done()
        },
    )
}

/// O texto dos documentos antigos fica quase sempre inteiro dentro do arquivo, com um byte ou dois em cada letra.
fn rough(path: &Path, hunt: &mut Hunt) -> io::Result<()> {
    for (coding, skip) in [(Coding::Ansi, 0), (Coding::Utf16, 0), (Coding::Utf16, 1)] {
        let mut file = open(path)?;
        file.read_exact(&mut [0; 1][..skip])?;
        plain(&mut file, coding, hunt)?;
        if hunt.is_done() {
            return Ok(());
        }
    }
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::how::How;
    use crate::linux::files::tests::Temp;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    /// Sem a caixa e o `pdftotext`, os testes dos PDFs não têm o que dizer.
    pub fn has_reader() -> bool {
        let can = cage::program("pdftotext").is_some()
            && cage::new()
                .args(["--", "/usr/bin/true"])
                .status()
                .is_ok_and(|status| status.success());
        if !can {
            eprintln!("sem bubblewrap ou pdftotext neste computador, e o teste não disse nada");
        }
        can
    }

    fn ask(path: &Path, wanted: &[(&str, How)]) -> io::Result<Vec<bool>> {
        let needles = wanted.iter().map(|(text, how)| Needle::new(text, how));
        let needles: Vec<Needle> = needles.map(|n| n.flatten().unwrap()).collect();
        find_inside(path, &needles.iter().collect::<Vec<_>>())
    }

    fn simple<const N: usize>(texts: [&str; N]) -> [(&str, How); N] {
        texts.map(|text| (text, How::default()))
    }

    /// Um PDF com estas linhas, uma embaixo da outra.
    fn page(lines: &[&str]) -> Vec<u8> {
        let mut text = String::from("BT /F1 12 Tf 14 TL 40 200 Td\n");
        for line in lines {
            text += &format!("({line}) Tj T*\n");
        }
        text += "ET";
        let parts = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let (mut out, mut places) = (String::from("%PDF-1.4\n"), Vec::new());
        for (at, part) in parts.iter().enumerate() {
            places.push(out.len());
            out += &format!("{} 0 obj\n{part}\nendobj\n", at + 1);
        }
        let start = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n", parts.len() + 1);
        for place in places {
            out += &format!("{place:010} 00000 n \n");
        }
        let count = parts.len() + 1;
        out += &format!("trailer << /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
        out.into_bytes()
    }

    /// Onde a linha acaba num PDF é só onde a página acabou.
    #[test]
    fn texto_partido_entre_duas_linhas_de_um_pdf_e_achado() {
        if !has_reader() {
            return;
        }
        let folder = Temp::new("pdf");
        let path = folder.at("a.pdf");
        std::fs::write(&path, page(&["Segue a nota", "fiscal de marco."])).unwrap();
        let how = How::default();
        let case = How { case: true, ..how };
        let regex = How { regex: true, ..how };
        let found = ask(
            &path,
            &[
                ("nota fiscal", how),
                ("nota fiscal", case),
                ("Nota fiscal", case),
                ("^fiscal", regex),
                ("nota.fiscal", regex),
                ("abril", how),
            ],
        );
        assert_eq!(found.unwrap(), [true, true, false, true, false, false]);
    }

    /// Quem não deu para ler não pode passar por quem não tem o texto.
    #[test]
    fn pdf_que_nao_abre_fica_como_nao_lido() {
        let folder = Temp::new("pdf-ruim");
        let path = folder.at("a.pdf");
        std::fs::write(&path, b"%PDF-1.4 e mais nada").unwrap();
        assert!(ask(&path, &simple(["nota"])).is_err());
    }

    #[test]
    fn email_e_documento_antigo() {
        let folder = Temp::new("antigos");
        let mail = folder.at("a.eml");
        std::fs::write(
            &mail,
            "Subject: contas\nContent-Transfer-Encoding: quoted-printable\n\na=C3=A7=C3=A3o",
        )
        .unwrap();
        let found = ask(&mail, &simple(["contas", "ação", "C3"]));
        assert_eq!(found.unwrap(), [true, true, false]);
        // O começo de um documento do Office antigo, e o texto com um byte e com dois em cada letra.
        let wide = |text: &'static str| text.encode_utf16().flat_map(u16::to_le_bytes);
        let mut raw = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        raw.extend(b"\0\0Prezado Jo\xe3o\0\0");
        raw.extend(wide("Segue a cobrança"));
        raw.push(0);
        raw.extend(wide("Até março"));
        let old = folder.at("a.doc");
        std::fs::write(&old, raw).unwrap();
        for text in ["prezado joão", "segue a cobranca", "ate marco"] {
            assert_eq!(ask(&old, &simple([text])).unwrap(), [true], "{text}");
        }
        assert!(ask(&old, &simple(["abril"])).is_err());
    }

    /// Um cano sem ninguém do outro lado prenderia a leitura para sempre.
    #[test]
    fn so_um_arquivo_comum_e_aberto() {
        let folder = Temp::new("canos");
        let pipe = folder.at("a.txt");
        let name = CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: o caminho termina em zero.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        std::fs::write(folder.at("b.txt"), "nota").unwrap();
        let link = folder.at("c.txt");
        std::os::unix::fs::symlink(folder.at("b.txt"), &link).unwrap();
        let needle = Needle::new("nota", &How::default()).flatten().unwrap();
        for path in [&pipe, &link] {
            assert_eq!(
                find(path, &[&needle], Coding::Any),
                Sight::Found(vec![false])
            );
            assert!(open(path).is_err());
        }
    }

    #[test]
    fn procurar_nao_muda_a_data_do_acesso() {
        use std::os::unix::fs::MetadataExt;
        let folder = Temp::new("acesso");
        let path = folder.at("a.txt");
        std::fs::write(&path, "nota").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000);
        let times = std::fs::FileTimes::new().set_accessed(old);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(times)
            .unwrap();
        let needle = Needle::new("nota", &How::default()).flatten().unwrap();
        assert_eq!(
            find(&path, &[&needle], Coding::Any),
            Sight::Found(vec![true])
        );
        assert_eq!(path.metadata().unwrap().atime(), 1000);
    }
}
