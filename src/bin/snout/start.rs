//! Com o que uma janela ou uma aba começa: a busca, o filtro e a ordem.
//!
//! Todas as janelas ficam no mesmo processo, porque uma a mais ali custa perto de 0,1 MB, e num processo só dela custaria outra vez os 4,4. Então quem abre o Snout de novo só entrega o pedido ao que já está aberto e termina.

use snout::kind::Kind;
use snout::pipe::wide;
use snout::property::LONGEST;
use snout::protocol::MAX_TEXT;
use snout::search::Order;
use snout::setup::{WINDOW, show_window};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_COPYDATA,
};

/// Diz que o WM_COPYDATA traz um destes, e não a resposta do seletor de pastas.
const MARK: usize = 0x534E_5354;
/// Quanto esperar pela janela que já está aberta, em milissegundos.
const PATIENCE: u32 = 3000;

/// Onde a busca aparece quando já há uma janela aberta.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    /// No lugar da que está lá.
    #[default]
    Here,
    Tab,
    Window,
}

impl Place {
    const ALL: [Self; 3] = [Self::Here, Self::Tab, Self::Window];
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub text: String,
    pub kind: Option<Kind>,
    /// Sem nenhuma, vale a última que a pessoa usou.
    pub order: Option<(Order, bool)>,
    /// A propriedade que ordena a lista no lugar de `order`, e se é da maior para a menor.
    pub by: Option<(String, bool)>,
    pub place: Place,
    /// Já com a tela de opções aberta.
    pub options: bool,
}

impl Start {
    /// Uma janela nova, sem busca nenhuma.
    pub fn window() -> Self {
        Self {
            place: Place::Window,
            ..Self::default()
        }
    }

    /// A janela com a tela de opções por cima, sem mexer na busca que estiver nela.
    pub fn options() -> Self {
        Self {
            options: true,
            ..Self::default()
        }
    }

    /// Entrega o pedido à janela que já estiver aberta. Devolve se havia uma.
    pub fn hand_over(&self) -> bool {
        if *self == Self::default() {
            return show_window();
        }
        // SAFETY: a classe é constante. Uma janela que feche no meio só faz as chamadas falharem, e os dados vivem durante o envio.
        unsafe {
            let window = FindWindowW(WINDOW, std::ptr::null());
            if window.is_null() {
                return false;
            }
            // Este processo acabou de ser aberto pela pessoa e pode ficar na frente. O outro só pode se ele deixar.
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            AllowSetForegroundWindow(owner);
            self.send(window)
        }
    }

    fn send(&self, window: HWND) -> bool {
        let raw = self.pack();
        let data = COPYDATASTRUCT {
            dwData: MARK,
            cbData: raw.len() as u32,
            lpData: raw.as_ptr() as *mut _,
        };
        let mut answer = 0;
        // SAFETY: a estrutura e os dados vivem até a chamada voltar.
        let is_sent = unsafe {
            let how = SMTO_ABORTIFHUNG | SMTO_BLOCK;
            let data = (&raw const data) as LPARAM;
            SendMessageTimeoutW(window, WM_COPYDATA, 0, data, how, PATIENCE, &mut answer)
        };
        is_sent != 0 && answer != 0
    }

    /// O pedido que veio num WM_COPYDATA. `None` se for outra coisa.
    ///
    /// # Safety
    /// `l` precisa ser o parâmetro da mensagem que está sendo atendida.
    pub unsafe fn received(l: LPARAM) -> Option<Self> {
        // SAFETY: nesta mensagem `l` aponta para a estrutura, e o Windows copiou para cá os dados que ela descreve.
        unsafe {
            let data = &*(l as *const COPYDATASTRUCT);
            if data.dwData != MARK || data.lpData.is_null() || data.cbData as usize > MAX_TEXT {
                return None;
            }
            let raw = std::slice::from_raw_parts(data.lpData.cast(), data.cbData as usize);
            Self::unpack(raw)
        }
    }

    /// Quatro números numa linha, com zero para o que não foi dito, a propriedade que ordena, se houver uma, e a busca depois dela.
    fn pack(&self) -> Vec<u8> {
        let place = self.place as usize;
        let kind = self.kind.map_or(0, |kind| kind as usize + 1);
        let order = self.order.map_or(0, |(order, is_descending)| {
            (order as usize) * 2 + is_descending as usize + 1
        });
        let options = self.options as u8;
        let by = self
            .by
            .as_ref()
            .map_or(String::new(), |(field, is_descending)| {
                format!(" {}{field}", if *is_descending { '-' } else { '+' })
            });
        format!("{place} {kind} {order} {options}{by}\n{}", self.text).into_bytes()
    }

    /// Qualquer programa pode mandar uma mensagem destas, então o que não fizer sentido é recusado inteiro.
    fn unpack(raw: &[u8]) -> Option<Self> {
        let (head, text) = std::str::from_utf8(raw).ok()?.split_once('\n')?;
        let mut parts = head.split(' ');
        let mut next = || parts.next()?.parse::<usize>().ok();
        let (place, kind, order) = (next()?, next()?, next()?);
        let options = next()? != 0;
        let by = match parts.next() {
            Some(by) => Some(property(by)?),
            None => None,
        };
        let kind = match kind.checked_sub(1) {
            Some(at) => Some(*Kind::ALL.get(at)?),
            None => None,
        };
        let order = match order.checked_sub(1) {
            Some(at) => Some((*Order::ALL.get(at / 2)?, at % 2 == 1)),
            None => None,
        };
        Some(Self {
            text: text.replace(char::is_control, " "),
            kind,
            order,
            by,
            place: *Place::ALL.get(place)?,
            options,
        })
    }
}

/// O sinal da ordem e o nome de uma propriedade, que nunca é mais do que letras, números e pontos.
fn property(by: &str) -> Option<(String, bool)> {
    let is_descending = by.starts_with('-');
    let field = by.strip_prefix(['-', '+'])?;
    let is_name = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
    let is_good = !field.is_empty() && field.len() <= LONGEST && field.chars().all(is_name);
    is_good.then(|| (field.to_owned(), is_descending))
}

/// O título da janela, que é como ela se chama na barra de tarefas. Com várias abertas, é a busca que diz qual é qual.
pub fn title(search: &str) -> Vec<u16> {
    let search = search.trim();
    if search.is_empty() {
        wide("Snout")
    } else {
        wide(&format!("{search} - Snout"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pedido_vai_e_volta() {
        for start in [
            Start::default(),
            Start::window(),
            Start::options(),
            Start {
                text: "ação \"nota fiscal\" 🎉".into(),
                kind: Some(Kind::Picture),
                order: Some((Order::Size, true)),
                by: None,
                place: Place::Window,
                options: true,
            },
            Start {
                text: "praia".into(),
                by: Some(("Snout.Width".into(), true)),
                ..Start::default()
            },
            Start {
                by: Some(("System.Music.Artist".into(), false)),
                ..Start::default()
            },
            Start {
                kind: Some(Kind::ALL[0]),
                order: Some((Order::ALL[0], false)),
                ..Start::default()
            },
        ] {
            assert_eq!(Start::unpack(&start.pack()), Some(start));
        }
    }

    #[test]
    fn pedido_estragado_e_recusado() {
        for bad in [
            &b""[..],
            b"0 0 0 0",
            b"0 0 0\nfoto",
            b"9 0 0 0\nfoto",
            b"0 99 0 0\nfoto",
            b"0 0 99 0\nfoto",
            b"-1 0 0 0\nfoto",
            b"0 0 0 0 Snout.Width\nfoto",
            b"0 0 0 0 +\nfoto",
            b"0 0 0 0 +a/b\nfoto",
            b"0 0 0 0\n\xFF",
        ] {
            assert_eq!(Start::unpack(bad), None, "{bad:?}");
        }
        // Uma quebra de linha no meio não cabe num campo de uma linha só.
        assert_eq!(Start::unpack(b"0 0 0 0\na\nb").unwrap().text, "a b");
    }

    #[test]
    fn mensagem_de_outro_assunto_nao_e_pedido() {
        let raw = Start::window().pack();
        let read = |mark, size| {
            let data = COPYDATASTRUCT {
                dwData: mark,
                cbData: size as u32,
                lpData: raw.as_ptr() as *mut _,
            };
            // SAFETY: é a estrutura que a mensagem traz, e quem recusa pelo tamanho não chega a ler os dados.
            unsafe { Start::received((&raw const data) as LPARAM) }
        };
        assert_eq!(read(MARK, raw.len()), Some(Start::window()));
        assert_eq!(read(MARK + 1, raw.len()), None);
        assert_eq!(read(MARK, MAX_TEXT * 2), None);
        assert_eq!(read(MARK, 0), None);
    }

    #[test]
    fn titulo_diz_qual_e_a_janela() {
        let read = |search| String::from_utf16(&title(search)).unwrap();
        assert_eq!(read("  "), "Snout\0");
        assert_eq!(read("foto praia "), "foto praia - Snout\0");
    }
}
