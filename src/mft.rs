//! Interpretação dos registros da MFT, a tabela em que o NTFS guarda uma entrada por arquivo.
//!
//! Aqui só há leitura de bytes: nada abre disco, o que permite testar com registros montados à mão. Os dados vêm de um volume que pode estar corrompido, então todo acesso confere os limites e devolve `None` em vez de falhar.

use crate::attributes::KEPT;
use crate::build::{Data, short_time};

/// Número do registro da pasta raiz do volume.
pub const ROOT: u64 = 5;
/// Os primeiros registros são do próprio NTFS: a MFT, o mapa de clusters, a pasta `` e outros.
const FIRST_COMMON: u64 = 24;

pub fn is_internal(record: u64) -> bool {
    record < FIRST_COMMON && record != ROOT
}

/// Uma referência do NTFS guarda o número do registro nos 48 bits de baixo; o resto conta reutilizações.
pub const RECORD_MASK: u64 = 0xFFFF_FFFF_FFFF;
/// Nome curto no formato 8.3, criado só por compatibilidade com o DOS.
const NAMESPACE_DOS: u8 = 2;

const STANDARD_INFORMATION: u32 = 0x10;
const ATTRIBUTE_LIST: u32 = 0x20;
const FILE_NAME: u32 = 0x30;
const DATA: u32 = 0x80;
const END: u32 = 0xFFFF_FFFF;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Segundos desde 1601, a partir da data do Windows em unidades de 100 ns.
pub fn seconds(filetime: u64) -> u64 {
    filetime / 10_000_000
}

/// O NTFS troca os dois últimos bytes de cada 512 por um marcador, para notar gravação interrompida. Devolve os bytes originais ao lugar, ou `false` se o registro estiver incompleto.
pub fn restore_sectors(record: &mut [u8]) -> bool {
    let inner = |record: &mut [u8]| -> Option<()> {
        if record.get(..4)? != b"FILE" {
            return None;
        }
        let at = u16_at(record, 4)? as usize;
        let count = u16_at(record, 6)? as usize;
        let marker = u16_at(record, at)?;
        for sector in 1..count {
            let end = sector * 512;
            if u16_at(record, end - 2)? != marker {
                return None;
            }
            let saved = u16_at(record, at + sector * 2)?;
            record[end - 2..end].copy_from_slice(&saved.to_le_bytes());
        }
        Some(())
    };
    inner(record).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    /// `None` é um trecho esparso, sem lugar no disco.
    pub cluster: Option<u64>,
    pub clusters: u64,
}

/// Lista de trechos do disco ocupados por um atributo.
pub fn runs(list: &[u8]) -> Option<Vec<Run>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut cluster = 0i64;
    loop {
        let header = *list.get(at)?;
        at += 1;
        if header == 0 {
            return Some(out);
        }
        let (len_size, offset_size) = (header as usize & 15, header as usize >> 4);
        if len_size == 0 || len_size > 8 || offset_size > 8 {
            return None;
        }
        let read = |at: usize, size: usize| -> Option<i64> {
            let bytes = list.get(at..at + size)?;
            let sign = if bytes.last()? & 0x80 != 0 { 0xFF } else { 0 };
            let mut full = [sign; 8];
            full[..size].copy_from_slice(bytes);
            Some(i64::from_le_bytes(full))
        };
        let clusters = u64::try_from(read(at, len_size)?).ok()?;
        at += len_size;
        let start = if offset_size == 0 {
            None
        } else {
            cluster = cluster.checked_add(read(at, offset_size)?)?;
            at += offset_size;
            Some(u64::try_from(cluster).ok()?)
        };
        out.push(Run {
            cluster: start,
            clusters,
        });
    }
}

/// Um nome do arquivo. Hard links têm vários, cada um na sua pasta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link<'a> {
    pub parent: u64,
    /// UTF-16LE, como está no disco.
    pub name: &'a [u8],
}

#[derive(Default, Debug)]
pub struct Record<'a> {
    pub is_dir: bool,
    /// Quantas vezes o registro já foi reaproveitado. Separa o arquivo atual de um apagado que tinha o mesmo número.
    pub sequence: u16,
    /// Registro principal, quando este é só uma continuação.
    pub base: Option<u64>,
    pub modified: Option<u64>,
    pub created: Option<u64>,
    pub accessed: Option<u64>,
    /// Sem o que diz que é uma pasta, que aqui está em `is_dir`.
    pub attributes: u32,
    pub size: Option<u64>,
    pub links: Vec<Link<'a>>,
    pub list: Option<List<'a>>,
}

/// Lista dos registros que continuam este, usada quando os atributos não cabem em um só.
#[derive(Debug)]
pub enum List<'a> {
    Here(&'a [u8]),
    OnDisk { runs: Vec<Run>, size: u64 },
}

struct Attribute<'a> {
    kind: u32,
    bytes: &'a [u8],
}

impl<'a> Attribute<'a> {
    fn is_unnamed(&self) -> bool {
        self.bytes.get(9) == Some(&0)
    }

    fn on_disk(&self) -> bool {
        self.bytes.get(8) != Some(&0)
    }

    fn value(&self) -> Option<&'a [u8]> {
        let len = u32_at(self.bytes, 0x10)? as usize;
        let at = u16_at(self.bytes, 0x14)? as usize;
        self.bytes.get(at..at.checked_add(len)?)
    }

    fn first_cluster(&self) -> Option<u64> {
        u64_at(self.bytes, 0x10)
    }

    fn real_size(&self) -> Option<u64> {
        u64_at(self.bytes, 0x30)
    }

    fn run_list(&self) -> Option<&'a [u8]> {
        self.bytes.get(u16_at(self.bytes, 0x20)? as usize..)
    }
}

fn attributes(record: &[u8]) -> impl Iterator<Item = Attribute<'_>> {
    let used = u32_at(record, 0x18)
        .map_or(0, |n| n as usize)
        .min(record.len());
    let mut at = u16_at(record, 0x14).map_or(used, |n| n as usize);
    std::iter::from_fn(move || {
        let rest = record.get(at..used)?;
        let kind = u32_at(rest, 0)?;
        let len = u32_at(rest, 4)? as usize;
        if kind == END || len < 0x18 {
            return None;
        }
        at += len;
        Some(Attribute {
            kind,
            bytes: rest.get(..len)?,
        })
    })
}

impl<'a> Record<'a> {
    /// `None` para registro livre ou ilegível. Espera os setores já restaurados.
    pub fn parse(record: &'a [u8]) -> Option<Self> {
        if record.get(..4)? != b"FILE" {
            return None;
        }
        let flags = u16_at(record, 0x16)?;
        if flags & 1 == 0 {
            return None;
        }
        let base = u64_at(record, 0x20)? & RECORD_MASK;
        let mut out = Record {
            is_dir: flags & 2 != 0,
            sequence: u16_at(record, 0x10)?,
            base: (base != 0).then_some(base),
            ..Default::default()
        };
        for attribute in attributes(record) {
            out.read(&attribute);
        }
        Some(out)
    }

    fn read(&mut self, attribute: &Attribute<'a>) -> Option<()> {
        match attribute.kind {
            STANDARD_INFORMATION => {
                let value = attribute.value()?;
                self.created = u64_at(value, 0);
                self.modified = u64_at(value, 8);
                self.accessed = u64_at(value, 24);
                self.attributes = u32_at(value, 32)? & KEPT;
            }
            ATTRIBUTE_LIST => {
                self.list = Some(if attribute.on_disk() {
                    List::OnDisk {
                        runs: runs(attribute.run_list()?)?,
                        size: attribute.real_size()?,
                    }
                } else {
                    List::Here(attribute.value()?)
                });
            }
            FILE_NAME => {
                let value = attribute.value()?;
                if *value.get(0x41)? != NAMESPACE_DOS {
                    let len = *value.get(0x40)? as usize * 2;
                    self.links.push(Link {
                        parent: u64_at(value, 0)? & RECORD_MASK,
                        name: value.get(0x42..0x42 + len)?,
                    });
                }
            }
            DATA if attribute.is_unnamed() => {
                if !attribute.on_disk() {
                    self.size = Some(attribute.value()?.len() as u64);
                } else if attribute.first_cluster()? == 0 {
                    // Só o primeiro pedaço traz o tamanho; os seguintes repetem o campo com lixo.
                    self.size = Some(attribute.real_size()?);
                }
            }
            _ => {}
        }
        Some(())
    }
}

impl Record<'_> {
    /// O que este registro diz do arquivo. O tamanho pode estar num dos que o continuam.
    pub fn data(&self) -> Data {
        let time = |time: Option<u64>| short_time(seconds(time.unwrap_or(0)));
        Data {
            size: self.size.unwrap_or(0),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            seen: 0,
            attributes: self.attributes,
        }
    }
}

/// Trechos do conteúdo sem nome deste registro, com a posição em que cada pedaço começa.
pub fn data_runs(record: &[u8]) -> Vec<(u64, Vec<Run>)> {
    attributes(record)
        .filter(|a| a.kind == DATA && a.is_unnamed() && a.on_disk())
        .filter_map(|a| Some((a.first_cluster()?, runs(a.run_list()?)?)))
        .collect()
}

/// Registros citados numa lista de atributos, sem repetir vizinhos.
pub fn listed_records(list: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(len), Some(record)) = (u16_at(list, at + 4), u64_at(list, at + 0x10)) {
        if len < 0x1A {
            break;
        }
        let record = record & RECORD_MASK;
        if !out.contains(&record) {
            out.push(record);
        }
        at += len as usize;
    }
    out
}

/// Monta registros no formato do disco, para os testes.
#[cfg(test)]
pub mod fake {
    pub struct Builder {
        bytes: Vec<u8>,
    }

    impl Builder {
        pub fn new(is_dir: bool, base: u64) -> Self {
            let mut bytes = vec![0u8; 0x38];
            bytes[..4].copy_from_slice(b"FILE");
            bytes[4..6].copy_from_slice(&0x30u16.to_le_bytes());
            bytes[6..8].copy_from_slice(&3u16.to_le_bytes());
            bytes[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
            bytes[0x16] = if is_dir { 3 } else { 1 };
            bytes[0x20..0x28].copy_from_slice(&base.to_le_bytes());
            Self { bytes }
        }

        pub fn sequence(mut self, sequence: u16) -> Self {
            self.bytes[0x10..0x12].copy_from_slice(&sequence.to_le_bytes());
            self
        }

        fn attribute(mut self, kind: u32, on_disk: bool, body: &[u8]) -> Self {
            let len = (body.len() + 0x10).next_multiple_of(8);
            let start = self.bytes.len();
            self.bytes.extend(kind.to_le_bytes());
            self.bytes.extend((len as u32).to_le_bytes());
            self.bytes.push(on_disk as u8);
            self.bytes.extend([0; 7]);
            self.bytes.extend(body);
            self.bytes.resize(start + len, 0);
            self
        }

        fn resident(self, kind: u32, value: &[u8]) -> Self {
            let mut body = Vec::new();
            body.extend((value.len() as u32).to_le_bytes());
            body.extend(0x18u16.to_le_bytes());
            body.extend([0; 2]);
            body.extend(value);
            self.attribute(kind, false, &body)
        }

        pub fn modified(self, filetime: u64) -> Self {
            self.about([0, filetime, 0], 0)
        }

        /// Criação, modificação e último acesso, e os atributos.
        pub fn about(self, times: [u64; 3], attributes: u32) -> Self {
            let mut value = [0u8; 0x30];
            for (at, time) in [0, 8, 24].into_iter().zip(times) {
                value[at..at + 8].copy_from_slice(&time.to_le_bytes());
            }
            value[32..36].copy_from_slice(&attributes.to_le_bytes());
            self.resident(super::STANDARD_INFORMATION, &value)
        }

        pub fn link(self, parent: u64, name: &str, namespace: u8) -> Self {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut value = vec![0u8; 0x42];
            // O contador de reutilização nos bits de cima tem de ser ignorado na leitura.
            value[..8].copy_from_slice(&(parent | 7 << 48).to_le_bytes());
            value[0x40] = units.len() as u8;
            value[0x41] = namespace;
            value.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            self.resident(super::FILE_NAME, &value)
        }

        pub fn small_data(self, len: usize) -> Self {
            self.resident(super::DATA, &vec![0xAA; len])
        }

        pub fn big_data(self, first_cluster: u64, size: u64, run_list: &[u8]) -> Self {
            let mut body = vec![0u8; 0x30];
            body[..8].copy_from_slice(&first_cluster.to_le_bytes());
            body[0x10..0x12].copy_from_slice(&0x40u16.to_le_bytes());
            body[0x20..0x28].copy_from_slice(&size.to_le_bytes());
            body.extend(run_list);
            self.attribute(super::DATA, true, &body)
        }

        pub fn list(self, records: &[u64]) -> Self {
            let mut value = Vec::new();
            for record in records {
                let mut entry = [0u8; 0x20];
                entry[4..6].copy_from_slice(&0x20u16.to_le_bytes());
                entry[0x10..0x18].copy_from_slice(&(record | 3 << 48).to_le_bytes());
                value.extend(entry);
            }
            self.resident(super::ATTRIBUTE_LIST, &value)
        }

        /// Fecha o registro em 1024 bytes, com os setores protegidos como no disco.
        pub fn on_disk(mut self) -> Vec<u8> {
            self.bytes.extend(super::END.to_le_bytes());
            let used = self.bytes.len() as u32 + 4;
            self.bytes[0x18..0x1C].copy_from_slice(&used.to_le_bytes());
            assert!(self.bytes.len() < 1022, "registro de teste grande demais");
            self.bytes.resize(1024, 0);
            self.bytes[0x30..0x32].copy_from_slice(&[0x55, 0x66]);
            for sector in 1..3 {
                let end = sector * 512;
                let saved = [self.bytes[end - 2], self.bytes[end - 1]];
                self.bytes[0x30 + sector * 2..][..2].copy_from_slice(&saved);
                self.bytes[end - 2..end].copy_from_slice(&[0x55, 0x66]);
            }
            self.bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Builder;
    use super::*;
    use crate::build::EPOCH;

    fn name(link: &Link) -> String {
        let mut out = Vec::new();
        crate::fold::utf16le_into(link.name, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn le_arquivo_comum_e_descarta_o_nome_do_dos() {
        let mut raw = Builder::new(false, 0)
            .modified(1234)
            .link(40, "RELATR~1.TXT", 2)
            .link(40, "Relatório final.txt", 1)
            .small_data(77)
            .on_disk();
        assert!(restore_sectors(&mut raw));
        let r = Record::parse(&raw).unwrap();
        assert!(!r.is_dir && r.base.is_none());
        assert_eq!((r.modified, r.size), (Some(1234), Some(77)));
        assert_eq!(r.links.len(), 1);
        assert_eq!(
            (r.links[0].parent, name(&r.links[0]).as_str()),
            (40, "Relatório final.txt")
        );
    }

    #[test]
    fn datas_e_atributos_vem_do_registro() {
        let at = |seconds: u64| (seconds + EPOCH) * 10_000_000 + 1;
        // O bit alto é um dos que só servem ao NTFS, e o `0x20` diz que o arquivo mudou desde a última cópia.
        let mut raw = Builder::new(false, 0)
            .about([at(5), at(7), at(9)], 0x1000_0023)
            .small_data(3)
            .on_disk();
        restore_sectors(&mut raw);
        let wanted = Data {
            size: 3,
            modified: 7,
            created: 5,
            accessed: 9,
            seen: 0,
            attributes: 0x23,
        };
        assert_eq!(Record::parse(&raw).unwrap().data(), wanted);
        let mut raw = Builder::new(false, 0).on_disk();
        restore_sectors(&mut raw);
        assert_eq!(Record::parse(&raw).unwrap().data(), Data::default());
    }

    #[test]
    fn hard_links_viram_varios_nomes() {
        let mut raw = Builder::new(false, 0)
            .link(40, "a", 0)
            .link(41, "b", 3)
            .on_disk();
        restore_sectors(&mut raw);
        let r = Record::parse(&raw).unwrap();
        assert_eq!(
            r.links.iter().map(|l| l.parent).collect::<Vec<_>>(),
            [40, 41]
        );
    }

    #[test]
    fn tamanho_vem_so_do_primeiro_pedaco() {
        let big = 5_000_000_000;
        let mut first = Builder::new(false, 0).big_data(0, big, &[0]).on_disk();
        let mut later = Builder::new(false, 90).big_data(16, 999, &[0]).on_disk();
        restore_sectors(&mut first);
        restore_sectors(&mut later);
        assert_eq!(Record::parse(&first).unwrap().size, Some(big));
        let later = Record::parse(&later).unwrap();
        assert_eq!((later.size, later.base), (None, Some(90)));
    }

    #[test]
    fn registro_livre_ou_rasgado_e_ignorado() {
        let mut free = Builder::new(false, 0).link(5, "x", 1).on_disk();
        free[0x16] = 0;
        restore_sectors(&mut free);
        assert!(Record::parse(&free).is_none());

        let mut torn = Builder::new(false, 0).on_disk();
        torn[510] = 0;
        assert!(!restore_sectors(&mut torn));
        assert!(!restore_sectors(&mut [0u8; 1024]));
    }

    #[test]
    fn registro_corrompido_nunca_trava() {
        let good = Builder::new(false, 0)
            .modified(1)
            .link(5, "nome.txt", 1)
            .big_data(0, 10, &[0x11, 1, 2, 0])
            .list(&[7, 8])
            .on_disk();
        for at in 0..400 {
            for value in [0u8, 1, 0x7F, 0xFF] {
                let mut raw = good.clone();
                raw[at] = value;
                restore_sectors(&mut raw);
                Record::parse(&raw);
                data_runs(&raw);
            }
        }
    }

    #[test]
    fn trechos_com_salto_para_tras_e_esparso() {
        let list = [0x21, 0x10, 0x00, 0x01, 0x11, 0x08, 0xF0, 0x01, 0x04, 0x00];
        assert_eq!(
            runs(&list).unwrap(),
            [
                Run {
                    cluster: Some(256),
                    clusters: 16
                },
                Run {
                    cluster: Some(240),
                    clusters: 8
                },
                Run {
                    cluster: None,
                    clusters: 4
                },
            ]
        );
        assert!(runs(&[0x21, 0x10]).is_none());
        assert!(
            runs(&[0x11, 0x01, 0xFF, 0x00]).is_none(),
            "cluster negativo"
        );
    }

    #[test]
    fn lista_de_continuacao() {
        let mut raw = Builder::new(false, 0).list(&[90, 90, 91]).on_disk();
        restore_sectors(&mut raw);
        let r = Record::parse(&raw).unwrap();
        let Some(List::Here(list)) = r.list else {
            panic!("lista deveria estar no registro")
        };
        assert_eq!(listed_records(list), [90, 91]);
    }

    #[test]
    fn data_em_segundos() {
        assert_eq!(seconds(133_000_000_000_000_000), 13_300_000_000);
    }
}
