//! Os documentos do Word, do Excel, do PowerPoint e do LibreOffice e os livros em EPUB, que são arquivos ZIP com uma parte só para o que o documento diz de si.

use super::*;
use crate::zip::{self, Part};

/// O texto inteiro de uma dessas partes, que é sempre pequena.
fn page<F: Read + Seek>(file: &mut F, parts: &[Part], name: &str) -> Option<String> {
    let part = parts.iter().find(|part| part.name == name)?;
    let mut raw = Vec::new();
    zip::open(file, part, |piece| {
        raw.extend(piece);
        raw.len() < MOST
    })
    .ok()?;
    Some(String::from_utf8_lossy(&raw).into_owned())
}

/// Quais elementos dizem cada propriedade. O primeiro que houver é o que vale.
const WORDS: [(&str, &str); 14] = [
    ("dc:title", names::TITLE),
    ("meta:initial-creator", names::AUTHOR),
    ("dc:creator", names::AUTHOR),
    ("dc:subject", names::SUBJECT),
    ("cp:keywords", names::KEYWORDS),
    ("meta:keyword", names::KEYWORDS),
    ("cp:category", names::CATEGORY),
    ("dc:description", names::COMMENT),
    ("dc:rights", names::COPYRIGHT),
    ("Company", names::COMPANY),
    ("Pages", names::PAGES),
    ("Words", names::WORDS),
    ("Slides", names::SLIDES),
    ("dc:publisher", names::COMPANY),
];

fn words(xml: &str, tags: &mut Tags) {
    for (name, field) in WORDS {
        if tags.get(field).is_some() {
            continue;
        }
        for text in elements(xml, name) {
            let text = plain(text);
            if [names::PAGES, names::WORDS, names::SLIDES].contains(&field) {
                tags.number(field, text.parse::<u32>().unwrap_or(0));
            } else {
                tags.more(field, &text);
            }
        }
    }
    // O LibreOffice põe as contagens nos atributos de um elemento só.
    for (name, field) in [
        ("meta:page-count=\"", names::PAGES),
        ("meta:word-count=\"", names::WORDS),
    ] {
        if let Some((_, rest)) = xml.split_once(name) {
            let text = rest.split('"').next().unwrap_or_default();
            tags.number(field, text.parse::<u32>().unwrap_or(0));
        }
    }
}

pub fn read<F: Read + Seek>(file: &mut F, ending: &[u8], tags: &mut Tags) -> Option<()> {
    let parts = zip::parts(file).ok()?;
    if ending == b"epub" {
        let name = parts.iter().find(|part| part.name.ends_with(".opf"))?;
        words(&page(file, &parts, &name.name)?, tags);
        return Some(());
    }
    for name in ["docProps/core.xml", "docProps/app.xml", "meta.xml"] {
        if let Some(xml) = page(file, &parts, name) {
            words(&xml, tags);
        }
    }
    Some(())
}

/// O que o `pdfinfo` conta de um PDF, uma coisa em cada linha.
pub fn page_info(text: &str) -> Tags {
    let mut tags = Tags::default();
    for line in text.lines() {
        let Some((name, text)) = line.split_once(':') else {
            continue;
        };
        match name {
            "Title" => tags.text(names::TITLE, text),
            "Author" => tags.text(names::AUTHOR, text),
            "Subject" => tags.text(names::SUBJECT, text),
            "Keywords" => tags.text(names::KEYWORDS, text),
            "Pages" => tags.number(names::PAGES, text.trim().parse::<u32>().unwrap_or(0)),
            _ => {}
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::*;

    #[test]
    fn documento_diz_quem_escreveu_e_quantas_paginas_tem() {
        let raw = zip::tests::stored(&[
            ("[Content_Types].xml", b"<Types/>"),
            (
                "docProps/core.xml",
                "<cp:coreProperties><dc:title>Contrato</dc:title><dc:creator>João &amp; Ana</dc:creator><cp:keywords></cp:keywords></cp:coreProperties>".as_bytes(),
            ),
            (
                "docProps/app.xml",
                b"<Properties><Pages>12</Pages><Words>3400</Words><Company>Snout</Company></Properties>",
            ),
        ]);
        let tags = read_all(raw, "docx");
        assert_eq!(text(&tags, names::TITLE), "Contrato");
        assert_eq!(text(&tags, names::AUTHOR), "João & Ana");
        assert_eq!(number(&tags, names::PAGES), 12.0);
        assert_eq!(number(&tags, names::WORDS), 3400.0);
        assert!(tags.get(names::KEYWORDS).is_none());

        let raw = zip::tests::stored(&[(
            "meta.xml",
            br#"<office:meta><meta:initial-creator>Ana</meta:initial-creator><dc:creator>Outro</dc:creator><meta:keyword>casa</meta:keyword><meta:keyword>obra</meta:keyword><meta:document-statistic meta:page-count="3" meta:word-count="250"/></office:meta>"#,
        )]);
        let tags = read_all(raw, "odt");
        assert_eq!(text(&tags, names::AUTHOR), "Ana");
        assert_eq!(text(&tags, names::KEYWORDS), "casa; obra");
        assert_eq!(number(&tags, names::PAGES), 3.0);
    }

    #[test]
    fn pdf_conta_pelo_pdfinfo() {
        let tags = page_info(
            "Title:           Ata: 12/03\nAuthor:  \nPages:           7\nEncrypted:       no\n",
        );
        assert_eq!(text(&tags, names::TITLE), "Ata: 12/03");
        assert!(tags.get(names::AUTHOR).is_none());
        assert_eq!(number(&tags, names::PAGES), 7.0);
    }
}
