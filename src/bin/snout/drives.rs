//! Os discos do índice como a tela os mostra e o que dá para mandar fazer com cada um. Quem sabe deles é o serviço, e quem desenha a tela é cada janela.

use snout::protocol::{Alter, DiskInfo, Standing};
use snout::text::Text;

/// Um disco, com o que só o sistema sabe dele.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub info: DiskInfo,
    /// A letra e o nome dele ou, no Linux, onde ele está montado.
    pub title: String,
    pub system: String,
}

impl Drive {
    pub fn is_out(&self) -> bool {
        self.info.standing == Standing::Out
    }
}

/// O que o botão faria com este disco. O último que resta não sai.
pub fn turn(all: &[Drive], at: usize) -> Option<Alter> {
    let this = all.get(at)?;
    let serial = this.info.serial;
    if this.is_out() {
        return Some(Alter::TakeIn(serial));
    }
    let mut staying = all.iter().filter(|other| !other.is_out());
    let is_last = staying.all(|other| other.info.serial == serial);
    (!is_last).then_some(Alter::LeaveOut(serial))
}

pub fn standing(t: &Text, drive: &Drive) -> &'static str {
    t.drives_standing[drive.info.standing as usize]
}

/// A linha como um leitor de tela a diz.
pub fn spoken(t: &Text, drive: &Drive) -> String {
    let parts = [&drive.title, &drive.system, standing(t, drive)];
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

/// O que dizer depois de uma mudança que deu certo.
pub fn done(t: &Text, alter: Alter) -> &'static str {
    match alter {
        Alter::LeaveOut(_) => t.drives_left,
        Alter::TakeIn(_) => t.drives_back,
        Alter::Again => t.drives_reading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    fn drive(title: &str, serial: u32, standing: Standing) -> Drive {
        Drive {
            info: DiskInfo {
                letter: 'D',
                serial,
                has_journal: true,
                standing,
            },
            title: title.into(),
            system: "NTFS".into(),
        }
    }

    #[test]
    fn ultimo_disco_nao_sai() {
        let mut all = vec![
            drive("C:", 1, Standing::Ready),
            drive("D:", 2, Standing::Reading),
            drive("E:", 3, Standing::Out),
        ];
        assert_eq!(turn(&all, 0), Some(Alter::LeaveOut(1)));
        assert_eq!(turn(&all, 2), Some(Alter::TakeIn(3)));
        assert_eq!(turn(&all, 3), None);
        all[1].info.standing = Standing::Out;
        assert_eq!(turn(&all, 0), None);
        assert_eq!(turn(&all, 1), Some(Alter::TakeIn(2)));
    }

    #[test]
    fn linha_de_um_disco_sem_nome_nem_resposta() {
        let [t, english] = BOTH;
        let mut one = drive("D: Fotos", 2, Standing::Out);
        assert_eq!(spoken(t, &one), "D: Fotos, NTFS, Fora da busca");
        (one.title, one.system) = ("D:".into(), String::new());
        one.info.standing = Standing::Closed;
        assert_eq!(spoken(english, &one), "D:, Couldn't be read");
    }
}
