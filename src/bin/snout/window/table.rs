//! The selected rows as text, the way a spreadsheet pastes it: one column at each tab character.

use super::{App, Column};
use crate::actions;
use snout::protocol::Row;
use std::io;

impl App {
    pub fn copy_table(&self, rows: &[Row]) -> io::Result<()> {
        let extras = self.extras.borrow();
        let titles: Vec<String> = extras.iter().map(|e| e.title().to_owned()).collect();
        // A column that was only partly read would come out with holes, as if the file didn't have that data.
        let texts: Option<Vec<_>> = rows.iter().map(|row| self.gather.known(row)).collect();
        let texts = texts.filter(|_| !titles.is_empty());
        let extras = texts.as_deref().map(|texts| (&titles[..], texts));
        let table = table(&self.columns.borrow(), rows, extras);
        actions::copy_text(self.window, &table)
    }
}

/// A name can have characters that Rust doesn't accept in a `String`, so everything travels as bytes.
fn table(columns: &[Column], rows: &[Row], extras: Option<(&[String], &[Vec<String>])>) -> Vec<u8> {
    let cell = |column: &Column, row: &Row| match column {
        Column::Name => row.name.clone(),
        Column::Folder => row.folder.clone(),
        column => column.text(row).into_bytes(),
    };
    let titles = extras.map_or(&[][..], |extras| extras.0);
    let head = columns.iter().map(|c| c.title().into_bytes());
    let head = head.chain(titles.iter().map(|t| t.clone().into_bytes()));
    let mut lines = vec![line(head)];
    for (at, row) in rows.iter().enumerate() {
        let known = extras.map_or(&[][..], |extras| &extras.1[at][..]);
        let extra = |at: usize| known.get(at).cloned().unwrap_or_default().into_bytes();
        let cells = columns.iter().map(|column| cell(column, row));
        lines.push(line(cells.chain((0..titles.len()).map(extra))));
    }
    lines.join(&b"\r\n"[..])
}

fn line(cells: impl Iterator<Item = Vec<u8>>) -> Vec<u8> {
    let clean = |mut cell: Vec<u8>| {
        for letter in cell.iter_mut().filter(|b| **b < b' ') {
            *letter = b' ';
        }
        cell
    };
    cells.map(clean).collect::<Vec<_>>().join(&b'\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_come_out_with_the_columns_of_the_list() {
        let row = |name: &str| Row {
            name: name.into(),
            folder: r"C:\fotos".into(),
            size: 512,
            ..Default::default()
        };
        let rows = [row("praia\tsul.jpg"), row("b.jpg")];
        let columns = [Column::Name, Column::Folder, Column::Size];
        let text = |extras| String::from_utf8(table(&columns, &rows, extras)).unwrap();
        let head: Vec<_> = columns.iter().map(|c| c.title()).collect();
        let head = head.join("\t");
        assert_eq!(
            text(None),
            format!("{head}\r\npraia sul.jpg\tC:\\fotos\t512 B\r\nb.jpg\tC:\\fotos\t512 B")
        );
        let titles = ["Largura".to_owned(), "Altura".to_owned()];
        // Whatever has no property at all comes with an empty list.
        let texts = [vec!["1920".to_owned(), "1080".to_owned()], Vec::new()];
        let all = text(Some((&titles, &texts)));
        let lines: Vec<_> = all.lines().collect();
        assert_eq!(lines[0], format!("{head}\tLargura\tAltura"));
        assert!(lines[1].ends_with("512 B\t1920\t1080"));
        assert!(lines[2].ends_with("512 B\t\t"));
    }
}
