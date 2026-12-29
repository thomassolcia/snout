//! O que a janela lembra de uma vez para a outra: tamanho, colunas e ordem.
//!
//! Fica no registro, na parte de quem usa. O filtro por tipo não entra: abrir o Snout com metade dos arquivos escondida pareceria defeito.

use crate::tastes::{NORMAL, Tastes};
use snout::design::{PANE, PANE_LEAST};
use snout::how::Manners;
use snout::pipe::wide;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};

pub const COLUMNS: usize = 9;
/// As que existiam quando a posição das larguras foi decidida. As das outras vão no fim, com o resto do que veio depois.
const FIRST_COLUMNS: usize = 5;
/// As mesmas, que são as que aparecem para quem abre pela primeira vez. As outras só com um pedido.
pub const FIRST_SHOWN: u32 = (1 << FIRST_COLUMNS) - 1;
/// Larguras de quem abre pela primeira vez, em pixels de uma tela a 100%.
pub const WIDTHS: [i32; COLUMNS] = [340, 300, 130, 96, 150, 150, 150, 150, 90];
/// Muda quando o significado de algum campo mudar, para uma versão não ler errado o que outra gravou.
const VERSION: u32 = 1;
const FIELDS: usize = 16 + COLUMNS;
/// Onde começam as larguras das outras colunas.
const MORE_WIDTHS: usize = OLD_FIELDS + 5;
/// O que as versões de antes da grade gravavam. De lá para cá cada novidade pôs o que é dela no fim.
const OLD_FIELDS: usize = 11 + FIRST_COLUMNS;
const NAME: &str = "Window";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Um bit para cada coluna que aparece.
    pub shown: u32,
    /// Larguras em pixels de uma tela a 100%.
    pub widths: [i32; COLUMNS],
    pub order: u32,
    pub is_descending: bool,
    pub has_filters: bool,
    pub is_on_top: bool,
    pub is_maximized: bool,
    /// Lugar da janela fora do modo maximizado. `None` na primeira vez.
    pub place: Option<[i32; 4]>,
    /// Lista ou grade, na ordem de `Look`.
    pub look: u32,
    /// Se as buscas feitas são guardadas.
    pub keeps_history: bool,
    /// Se o painel de visualização está aberto, e a largura dele numa tela a 100%.
    pub has_preview: bool,
    pub preview: i32,
    /// O que está ligado no menu Comparar os nomes.
    pub manners: Manners,
}

impl Settings {
    fn encode(&self) -> Vec<u8> {
        let place = self.place.unwrap_or_default();
        let flags = [
            self.is_descending,
            self.has_filters,
            self.is_on_top,
            self.is_maximized,
        ];
        let mut out = vec![VERSION, self.shown, self.order];
        out.extend(flags.map(u32::from));
        out.extend(place.map(|n| n as u32));
        let widths = self.widths.map(|n| n as u32);
        out.extend(&widths[..FIRST_COLUMNS]);
        out.extend([self.look, self.keeps_history as u32]);
        out.extend([self.has_preview as u32, self.preview as u32]);
        out.push(self.manners.bits() as u32);
        out.extend(&widths[FIRST_COLUMNS..]);
        out.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    /// `None` se o conteúdo não for desta versão. O registro é de quem usa, e qualquer programa dela pode ter mexido ali.
    fn decode(raw: &[u8]) -> Option<Self> {
        let (words, rest) = raw.as_chunks::<4>();
        let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let is_whole = rest.is_empty() && (OLD_FIELDS..=FIELDS).contains(&words.len());
        if !is_whole || words[0] != VERSION {
            return None;
        }
        let place = [7, 8, 9, 10].map(|i| words[i] as i32);
        let mut widths = WIDTHS;
        let first = &words[11..OLD_FIELDS];
        let more = words.get(MORE_WIDTHS..).unwrap_or_default();
        for (width, word) in widths.iter_mut().zip(first.iter().chain(more)) {
            *width = (*word as i32).clamp(40, 4000);
        }
        let is_sane = place[2].checked_sub(place[0]).is_some_and(|w| w > 100)
            && place[3].checked_sub(place[1]).is_some_and(|h| h > 100);
        Some(Self {
            shown: words[1],
            order: words[2],
            is_descending: words[3] != 0,
            has_filters: words[4] != 0,
            is_on_top: words[5] != 0,
            is_maximized: words[6] != 0,
            place: is_sane.then_some(place),
            widths,
            look: words.get(OLD_FIELDS).copied().unwrap_or(0),
            keeps_history: words.get(OLD_FIELDS + 1).is_none_or(|word| *word != 0),
            has_preview: words.get(OLD_FIELDS + 2).is_some_and(|word| *word != 0),
            preview: words
                .get(OLD_FIELDS + 3)
                .map_or(PANE, |word| (*word as i32).clamp(PANE_LEAST, 4000)),
            manners: words
                .get(OLD_FIELDS + 4)
                .and_then(|word| Manners::new(u8::try_from(*word).ok()?))
                .unwrap_or_default(),
        })
    }

    pub fn load(key: &str) -> Option<Self> {
        let mut raw = [0u8; FIELDS * 4];
        let mut size = raw.len() as u32;
        // SAFETY: os textos terminam em zero e o buffer tem o tamanho informado. Conteúdo maior que ele dá erro em vez de transbordar.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(NAME).as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                raw.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if result != 0 {
            return None;
        }
        let mut settings = Self::decode(&raw[..size as usize])?;
        if (size as usize) < raw.len() {
            // As colunas que ainda não existiam quando isto foi gravado nascem na medida do texto da lista, que a pessoa pode já ter aumentado.
            let text = Tastes::load(key).text as i32;
            for width in &mut settings.widths[FIRST_COLUMNS..] {
                *width = *width * text / NORMAL as i32;
            }
        }
        Some(settings)
    }

    /// Não conseguir guardar só faz a janela abrir como da primeira vez, e não vale uma mensagem.
    pub fn save(&self, key: &str) {
        Self::write(key, &self.encode());
    }

    fn write(key: &str, raw: &[u8]) {
        // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(NAME).as_ptr(),
                REG_BINARY,
                raw.as_ptr().cast(),
                raw.len() as u32,
            );
        }
    }

    pub fn area(place: [i32; 4]) -> RECT {
        let [left, top, right, bottom] = place;
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    fn some() -> Settings {
        Settings {
            shown: 0b10111,
            widths: [300, 200, 130, 96, 150, 151, 152, 153, 91],
            order: 3,
            is_descending: true,
            has_filters: false,
            is_on_top: true,
            is_maximized: false,
            place: Some([-1200, 40, -100, 700]),
            look: 2,
            keeps_history: false,
            has_preview: true,
            preview: 412,
            manners: Manners::new(0b10010).unwrap(),
        }
    }

    /// As que já eram guardadas quando havia menos colunas.
    fn first_widths() -> [i32; COLUMNS] {
        let mut widths = WIDTHS;
        widths[..FIRST_COLUMNS].copy_from_slice(&some().widths[..FIRST_COLUMNS]);
        widths
    }

    #[test]
    fn preferencias_vao_e_voltam_pelo_registro() {
        let key = format!(r"Software\snout-teste-janela-{}", std::process::id());
        assert_eq!(Settings::load(&key), None);
        some().save(&key);
        assert_eq!(Settings::load(&key), Some(some()));
        let first = Settings {
            place: None,
            ..some()
        };
        first.save(&key);
        assert_eq!(Settings::load(&key), Some(first));
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        assert_eq!(Settings::load(&key), None);
    }

    /// Atualizar o Snout não pode fazer a janela esquecer o tamanho e as colunas.
    #[test]
    fn preferencias_de_antes_da_grade_continuam_valendo() {
        let mut old = some().encode();
        old.truncate(OLD_FIELDS * 4);
        let expected = Settings {
            look: 0,
            keeps_history: true,
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
        old.truncate(OLD_FIELDS * 4 - 4);
        assert_eq!(Settings::decode(&old), None);
    }

    #[test]
    fn preferencias_de_antes_do_historico_continuam_valendo() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 1) * 4);
        let expected = Settings {
            keeps_history: true,
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferencias_de_antes_do_painel_continuam_valendo() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 2) * 4);
        let expected = Settings {
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferencias_de_antes_do_jeito_de_comparar_continuam_valendo() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 4) * 4);
        let expected = Settings {
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferencias_de_antes_das_outras_datas_continuam_valendo() {
        let mut old = some().encode();
        old.truncate(MORE_WIDTHS * 4);
        let expected = Settings {
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    /// Com o texto maior, uma data cortada seria a primeira coisa que a pessoa veria na coluna nova.
    #[test]
    fn coluna_nova_nasce_na_medida_do_texto_da_lista() {
        let key = &TestKey::new("colunas-novas").0;
        Tastes::keep_text(key, 150).unwrap();
        let whole = some().encode();
        Settings::write(key, &whole[..MORE_WIDTHS * 4]);
        let read = Settings::load(key).unwrap();
        assert_eq!(read.widths[..FIRST_COLUMNS], some().widths[..FIRST_COLUMNS]);
        assert_eq!(read.widths[FIRST_COLUMNS..], [225, 225, 225, 135]);
        // Depois de gravadas, elas já estão na medida certa.
        read.save(key);
        assert_eq!(Settings::load(key), Some(read));
    }

    #[test]
    fn conteudo_estranho_e_ignorado_ou_corrigido() {
        let good = some().encode();
        assert_eq!(Settings::decode(&[]), None);
        assert_eq!(Settings::decode(&good[..good.len() - 1]), None);
        let mut other = good.clone();
        other[0] += 1;
        assert_eq!(Settings::decode(&other), None, "outra versão");
        // Tudo em 0xFF depois da versão: larguras negativas e um lugar sem tamanho nenhum.
        let mut wild = vec![0xFF; good.len()];
        wild[..4].copy_from_slice(&VERSION.to_le_bytes());
        let read = Settings::decode(&wild).unwrap();
        assert_eq!(read.place, None);
        assert_eq!(read.widths, [40; COLUMNS]);
        assert_eq!(read.preview, PANE_LEAST);
        assert_eq!(read.manners, Manners::default());
    }
}
