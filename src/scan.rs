//! Varredura completa de um volume: transforma registros da MFT em itens do índice.

use crate::build::{Builder, Entry, NONE};
use crate::fold::utf16le_into;
use crate::index::VolumeInfo;
use crate::mft::{ROOT, Record, is_internal, restore_sectors, seconds};

/// Arquivo com atributos espalhados por mais de um registro. As partes podem chegar em qualquer ordem, então ele só é completado no fim.
struct Split {
    record: u32,
    is_dir: bool,
    size: u64,
    modified: u64,
    items: std::ops::Range<u32>,
}

/// Nome encontrado em um registro de continuação.
struct LooseName {
    base: u32,
    parent: u32,
    name: Vec<u8>,
}

pub struct Scanner<'b> {
    builder: &'b mut Builder,
    volume: u8,
    label: String,
    first_item: usize,
    /// Registro → item, só para pastas.
    folders: Vec<u32>,
    split: Vec<Split>,
    loose: Vec<LooseName>,
    loose_sizes: Vec<(u32, u64)>,
    name: Vec<u8>,
}

impl<'b> Scanner<'b> {
    /// `label` é o nome mostrado para a raiz, como `C:`.
    pub fn new(builder: &'b mut Builder, volume: u8, label: &str, records: usize) -> Self {
        Self {
            first_item: builder.len(),
            builder,
            volume,
            label: label.to_owned(),
            folders: vec![NONE; records],
            split: Vec::new(),
            loose: Vec::new(),
            loose_sizes: Vec::new(),
            name: Vec::new(),
        }
    }

    pub fn record(&mut self, number: u64, raw: &mut [u8]) {
        // Sem a pasta `` no índice, o que está dentro dela fica sem pai e também não entra.
        if is_internal(number) || !restore_sectors(raw) {
            return;
        }
        let (Ok(number), Some(record)) = (u32::try_from(number), Record::parse(raw)) else {
            return;
        };
        if let Some(base) = record.base {
            let Ok(base) = u32::try_from(base) else {
                return;
            };
            self.loose_sizes
                .extend(record.size.map(|size| (base, size)));
            for link in &record.links {
                let mut name = Vec::new();
                utf16le_into(link.name, &mut name);
                self.loose.push(LooseName {
                    base,
                    parent: link.parent as u32,
                    name,
                });
            }
            return;
        }
        let first = self.builder.len() as u32;
        let modified = seconds(record.modified.unwrap_or(0));
        let size = record.size.unwrap_or(0);
        if number as u64 == ROOT {
            let label = std::mem::take(&mut self.label);
            self.add(number, number, label.as_bytes(), true, 0, modified);
        } else {
            let mut name = std::mem::take(&mut self.name);
            for link in &record.links {
                name.clear();
                utf16le_into(link.name, &mut name);
                self.add(
                    number,
                    link.parent as u32,
                    &name,
                    record.is_dir,
                    size,
                    modified,
                );
            }
            self.name = name;
        }
        if record.list.is_some() {
            let items = first..self.builder.len() as u32;
            self.split.push(Split {
                record: number,
                is_dir: record.is_dir,
                size,
                modified,
                items,
            });
        }
    }

    /// O pai fica como número de registro até o fim, porque a pasta pode aparecer depois do arquivo.
    fn add(
        &mut self,
        record: u32,
        parent: u32,
        name: &[u8],
        is_dir: bool,
        size: u64,
        modified: u64,
    ) {
        let size = if is_dir { 0 } else { size };
        let entry = Entry {
            parent,
            is_dir,
            size,
            modified,
            volume: self.volume,
            record,
        };
        let item = self.builder.push(name, entry);
        if is_dir {
            if self.folders.len() <= record as usize {
                self.folders.resize(record as usize + 1, NONE);
            }
            self.folders[record as usize] = item;
        }
    }

    /// Completa os arquivos espalhados, liga cada item à sua pasta e registra o volume. Devolve `false` se a raiz não apareceu.
    pub fn finish(mut self, mut info: VolumeInfo) -> bool {
        self.split.sort_unstable_by_key(|s| s.record);
        let mut split = std::mem::take(&mut self.split);
        for (base, size) in std::mem::take(&mut self.loose_sizes) {
            if let Ok(at) = split.binary_search_by_key(&base, |s| s.record) {
                split[at].size = size;
                if !split[at].is_dir {
                    for item in split[at].items.clone() {
                        self.builder.set_data(item, size, split[at].modified);
                    }
                }
            }
        }
        for loose in std::mem::take(&mut self.loose) {
            if let Ok(at) = split.binary_search_by_key(&loose.base, |s| s.record) {
                let s = &split[at];
                self.add(
                    loose.base,
                    loose.parent,
                    &loose.name,
                    s.is_dir,
                    s.size,
                    s.modified,
                );
            }
        }
        for item in self.first_item..self.builder.len() {
            let record = self.builder.parent(item as u32) as usize;
            let folder = self.folders.get(record).copied().unwrap_or(NONE);
            self.builder.set_parent(item as u32, folder);
        }
        info.root = self.folders.get(ROOT as usize).copied().unwrap_or(NONE);
        let found = info.root != NONE;
        if found {
            self.builder.volume(info);
        }
        found
    }
}
