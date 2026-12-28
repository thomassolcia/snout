//! As buscas que valeram, para repetir sem escrever de novo.
//!
//! A lista muda a cada letra, então nem todo texto que passou pelo campo é uma busca. Entra o que levou a abrir, copiar ou mexer em algum item, e o que ficou um tempo na tela com resultados.
//!
//! Fica no registro, junto das preferências, e só é lido na hora de mostrar ou de acrescentar. Com a janela parada não ocupa memória nenhuma.

use memchr::memmem;
use snout::fold::folded;
use snout::pipe::wide;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_MULTI_SZ, RRF_RT_REG_MULTI_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};

/// Quantas buscas são lembradas. Mais que isso não cabe num menu sem rolar.
pub const MOST: usize = 20;
/// Em unidades de UTF-16. Quem cola uma página inteira no campo não quer ver aquilo de novo.
const LONGEST: usize = 260;
/// Quanto tempo na tela faz de um texto uma busca. Uma pausa no meio da palavra também chega a isso, e por isso a busca só é guardada quando a pessoa passa para outra.
const REST: Duration = Duration::from_secs(2);
const NAME: &str = "History";

/// O que está escrito no campo e a última busca que valeu mas ainda pode ser só o começo de outra.
#[derive(Default)]
pub struct Trail {
    text: String,
    since: Option<Instant>,
    waiting: Option<String>,
}

impl Trail {
    /// O campo passou a dizer `text`. `had_results` fala do que ele dizia antes. Devolve a busca que ficou para trás.
    pub fn typed(&mut self, text: &str, had_results: bool, now: Instant) -> Option<String> {
        self.rest(had_results, now);
        self.text = text.trim().to_owned();
        self.since = Some(now);
        self.waiting.take_if(|old| !is_related(old, &self.text))
    }

    /// A pessoa fez alguma coisa com um dos achados. Devolve a busca que levou a ele.
    pub fn used(&mut self) -> Option<String> {
        (self.since, self.waiting) = (None, None);
        Some(self.text.clone()).filter(|text| !text.is_empty())
    }

    pub fn closed(&mut self, had_results: bool, now: Instant) -> Option<String> {
        self.rest(had_results, now);
        self.since = None;
        self.waiting.take()
    }

    fn rest(&mut self, had_results: bool, now: Instant) {
        let is_long = |since| now.duration_since(since) >= REST;
        if had_results && !self.text.is_empty() && self.since.is_some_and(is_long) {
            self.waiting = Some(self.text.clone());
        }
    }
}

/// Um texto é o outro com alguma coisa a mais, ou seja, a pessoa ainda está acertando a mesma busca.
fn is_related(a: &str, b: &str) -> bool {
    let (a, b) = (folded(a.as_bytes()), folded(b.as_bytes()));
    !a.is_empty()
        && !b.is_empty()
        && (memmem::find(&a, &b).is_some() || memmem::find(&b, &a).is_some())
}

/// `None` se não vale a pena guardar.
fn clean(text: &str) -> Option<String> {
    let text = text.replace(char::is_control, " ");
    let text = text.trim();
    let is_short = text.encode_utf16().count() <= LONGEST;
    (!text.is_empty() && is_short).then(|| text.to_owned())
}

/// A lista com `text` na frente, sem repetir o que só muda em maiúsculas ou acentos.
fn with(mut list: Vec<String>, text: &str) -> Vec<String> {
    if let Some(text) = clean(text) {
        let same = folded(text.as_bytes());
        list.retain(|old| folded(old.as_bytes()) != same);
        list.insert(0, text);
        list.truncate(MOST);
    }
    list
}

/// Da mais nova para a mais velha.
pub fn load(key: &str) -> Vec<String> {
    let mut units = vec![0u16; MOST * (LONGEST + 1) + 2];
    let mut size = (units.len() * 2) as u32;
    // SAFETY: os textos terminam em zero e o buffer tem o tamanho informado. Conteúdo maior que ele dá erro em vez de transbordar.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            std::ptr::null_mut(),
            units.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 {
        return Vec::new();
    }
    // Qualquer programa da pessoa pode ter mexido ali, então o que vem passa pela mesma peneira.
    let texts = units[..size as usize / 2].split(|unit| *unit == 0);
    texts
        .filter_map(|text| clean(&String::from_utf16_lossy(text)))
        .take(MOST)
        .collect()
}

/// Não conseguir guardar uma busca não vale interromper ninguém.
pub fn add(key: &str, text: &str) {
    let mut units: Vec<u16> = Vec::new();
    for text in with(load(key), text) {
        units.extend(wide(&text));
    }
    if units.is_empty() {
        return;
    }
    units.push(0);
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(NAME).as_ptr(),
            REG_MULTI_SZ,
            units.as_ptr().cast(),
            units.len() as u32 * 2,
        );
    }
}

pub fn clear(key: &str) {
    // SAFETY: os textos terminam em zero.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(NAME).as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    /// Escreve cada texto depois de deixar o anterior na tela por tantos milissegundos, e fecha a janela. Devolve o que foi guardado, na ordem.
    fn kept(steps: &[(&str, u64)]) -> Vec<String> {
        let mut now = Instant::now();
        let mut trail = Trail::default();
        let mut out = Vec::new();
        for (text, stay) in steps {
            out.extend(trail.typed(text, true, now));
            now += Duration::from_millis(*stay);
        }
        out.extend(trail.closed(true, now));
        out
    }

    #[test]
    fn letras_no_caminho_nao_sao_buscas() {
        let word = [("c", 80), ("co", 90), ("con", 70), ("contrato", 5000)];
        assert_eq!(kept(&word), ["contrato"]);
        // Parou para pensar no meio, e só o texto final conta.
        assert_eq!(kept(&[("cont", 4000), ("contrato", 3000)]), ["contrato"]);
        assert_eq!(
            kept(&[("foto", 3000), ("minha foto", 3000)]),
            ["minha foto"]
        );
        // Passou depressa demais para ter sido lida.
        assert_eq!(kept(&[("contrato", 500)]), [""; 0]);
        assert_eq!(kept(&[("", 9000)]), [""; 0]);
    }

    #[test]
    fn busca_deixada_para_tras_e_guardada() {
        assert_eq!(kept(&[("contrato", 3000), ("", 9000)]), ["contrato"]);
        // Apagando letra por letra, o que valeu continua sendo a palavra inteira.
        let erased = [("nota", 3000), ("not", 50), ("no", 50), ("n", 50), ("", 9)];
        assert_eq!(kept(&erased), ["nota"]);
        // Marcou tudo e escreveu outra coisa por cima, que começa por uma letra que a primeira também tem.
        let other = [("contrato", 3000), ("n", 60), ("no", 60), ("nota", 3000)];
        assert_eq!(kept(&other), ["contrato", "nota"]);
        // A continuação não chegou a ser lida.
        let hurried = [("contrato", 3000), ("contrato x", 100), ("", 10)];
        assert_eq!(kept(&hurried), ["contrato"]);
    }

    #[test]
    fn busca_sem_resultado_nao_entra() {
        let now = Instant::now();
        let later = now + Duration::from_secs(9);
        let mut trail = Trail::default();
        trail.typed("zzzz", false, now);
        assert_eq!(trail.typed("", false, later), None);
        trail.typed("zzzz", false, now);
        assert_eq!(trail.closed(false, later), None);
    }

    #[test]
    fn busca_usada_entra_na_hora_e_uma_vez_so() {
        let now = Instant::now();
        let mut trail = Trail::default();
        assert_eq!(trail.used(), None);
        trail.typed(" foto ", true, now);
        assert_eq!(trail.used().as_deref(), Some("foto"));
        assert_eq!(trail.closed(true, now + Duration::from_secs(9)), None);
    }

    #[test]
    fn repetida_volta_para_a_frente() {
        let list = |texts: &[&str]| texts.iter().fold(Vec::new(), |list, text| with(list, text));
        assert_eq!(list(&["a", "b", "a"]), ["a", "b"]);
        assert_eq!(
            list(&["Relatório", "b", "relatorio"]),
            ["relatorio", "b"],
            "maiúsculas e acentos não fazem outra busca"
        );
        assert_eq!(list(&["a", "  ", "\t\r\n"]), ["a"]);
        assert_eq!(list(&["a\tb"]), ["a b"]);
        assert_eq!(list(&[&"é".repeat(LONGEST)]).len(), 1);
        assert_eq!(list(&[&"é".repeat(LONGEST + 1)]).len(), 0);
        let many: Vec<String> = (0..MOST + 5).map(|i| format!("busca {i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let kept = list(&many);
        assert_eq!(kept.len(), MOST);
        assert_eq!(kept[0], format!("busca {}", MOST + 4));
        assert_eq!(kept[MOST - 1], "busca 5");
    }

    #[test]
    fn historico_vai_e_volta_pelo_registro() {
        let key = format!(r"Software\snout-teste-historico-{}", std::process::id());
        assert_eq!(load(&key), [""; 0]);
        clear(&key);
        for text in [
            "tamanho:>1gb",
            "\"nota fiscal\" ação 🎉",
            r"d:\fotos & vídeos",
        ] {
            add(&key, text);
        }
        let all = [
            r"d:\fotos & vídeos",
            "\"nota fiscal\" ação 🎉",
            "tamanho:>1gb",
        ];
        assert_eq!(load(&key), all);
        // O mais comprido possível, na quantidade máxima, ainda precisa caber na leitura.
        for i in 0..MOST {
            add(&key, &format!("{i:03}{}", "x".repeat(LONGEST - 3)));
        }
        let full = load(&key);
        assert_eq!(full.len(), MOST);
        assert!(full[0].starts_with("019x") && full[MOST - 1].starts_with("000x"));
        clear(&key);
        assert_eq!(load(&key), [""; 0]);
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }
}
