//! A busca que precisa abrir os arquivos. Quem os abre é outro processo, e aqui só se decide quando começar, quando olhar de novo o que mudou e o que o rodapé diz enquanto isso.

use super::*;
use crate::sift::{Over, Progress, Sift, Stage};
use snout::local::Want;
use snout::sieve::Job;

/// Quanto esperar para olhar o que mudou no disco: no mínimo isto, e tantas vezes o que a leitura inteira levou. São os números do Windows.
const FRESH_AFTER: Duration = Duration::from_secs(5);
const FRESH_COST: u32 = 20;

/// A leitura desta busca, e a hora de ler as novidades.
#[derive(Default)]
pub struct Inside {
    sift: Option<Sift>,
    pub due: Option<Instant>,
}

impl Window {
    /// Começa a ler os arquivos, se o serviço achou uma lista que ainda ninguém peneirou, ou marca a hora de ler o que mudou nela.
    pub(super) fn look_into(&mut self, view: &View) {
        let is_wanted = (self.parts.wants.is_some() || self.extras.order.is_some())
            && self.parts.unclear.is_none()
            && view.serial == self.serial;
        if !is_wanted || view.status != Status::Ready {
            return;
        }
        let now = self.inside.sift.as_ref();
        if let Some(total) = view.base {
            if total > 0 && !now.is_some_and(|sift| sift.list == view.list) {
                self.read_inside(view.list, Over::All(total));
            }
            return;
        }
        let is_going = now.is_some_and(|sift| sift.stage() == Stage::Going);
        // Com a hora já marcada ela não pode mudar, senão um disco que não para de mudar nunca seria lido.
        if view.has_news && !is_going && self.inside.due.is_none() {
            let cost = now.map_or(Duration::ZERO, Sift::cost);
            self.inside.due = Some(Instant::now() + FRESH_AFTER.max(cost * FRESH_COST));
        }
    }

    fn read_inside(&mut self, list: u64, over: Over) {
        let job = Job {
            text: self.asked.clone(),
            manners: self.settings.manners,
            habits: Habits::current(),
            order: self.extras.order.clone(),
        };
        let bell = self.post.clone();
        // A anterior é cancelada antes de a nova nascer.
        self.inside = Inside::default();
        let sift = Sift::start(self.client.helper(), list, over, job, move || bell.ring());
        self.inside.sift = Some(sift);
    }

    /// Passou da hora de olhar o que mudou.
    pub(super) fn read_news(&mut self) {
        self.inside.due = None;
        let view = self.client.view();
        if view.has_news && view.serial == self.serial {
            self.read_inside(view.list, Over::News);
        }
    }

    /// Se a leitura que faz esta lista ainda não terminou. A que só confere o que mudou não conta, porque a lista de antes continua na tela.
    pub(super) fn is_growing(&self) -> bool {
        let sift = self.inside.sift.as_ref();
        sift.is_some_and(|sift| sift.stage() == Stage::Going && !sift.is_again)
    }

    /// Se alguém já leu, ou está lendo, os arquivos desta busca.
    pub(super) fn has_inside(&self) -> bool {
        self.inside.sift.is_some()
    }

    /// O que o rodapé diz enquanto os arquivos são lidos.
    pub(super) fn reading(&self) -> Option<String> {
        let sift = self.inside.sift.as_ref()?;
        reading(sift.stage(), sift.is_again, sift.progress())
    }

    /// O que ele diz sobre os que não deu para ler.
    pub(super) fn left_unread(&self) -> Option<String> {
        unread(self.inside.sift.as_ref()?.progress())
    }

    /// Acrescenta ao campo o termo que procura dentro dos arquivos, com o cursor entre as aspas dele. Se já houver um, a pessoa só volta para o campo.
    pub(super) fn look_inside(&mut self) {
        let mut has_one = false;
        if let Some(wants) = &self.parts.wants {
            wants.wants(&mut |want| has_one |= matches!(want, Want::Content(..)));
        }
        if has_one {
            return self.go_to_field();
        }
        let old = self.asked.trim_end();
        let space = if old.is_empty() { "" } else { " " };
        let new = format!("{old}{space}{}", text().inside.1);
        self.write(&new);
        self.field.go(new.len() - 1, false);
        self.wrote();
    }
}

/// Quantos arquivos já foram lidos, ou que a leitura parou. Reler só o que mudou não precisa de aviso.
fn reading(stage: Stage, is_again: bool, now: Progress) -> Option<String> {
    let t = text();
    match stage {
        Stage::Broken => Some(t.look_failed.to_owned()),
        Stage::Going if !is_again => Some(
            t.looking
                .replace('*', &line::number(now.seen.into()))
                .replace('#', &line::number(now.total.into())),
        ),
        _ => None,
    }
}

/// O que não deu para ler. Sem isto, um arquivo sem permissão pareceria não ter o texto.
fn unread(now: Progress) -> Option<String> {
    let t = text();
    let line = match now.unread {
        0 => return None,
        1 => t.unread.to_owned(),
        many => t.unread_many.replace('*', &line::number(many.into())),
    };
    Some(if now.is_lame {
        format!(" · {line} ({})", t.no_pages)
    } else {
        format!(" · {line}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rodape_diz_quanto_falta_e_o_que_ficou_sem_ler() {
        let t = text();
        let now = |unread, is_lame| Progress {
            seen: 1200,
            total: 5000,
            unread,
            is_lame,
        };
        let line = reading(Stage::Going, false, now(0, false)).unwrap();
        let [seen, total] = [1200, 5000].map(line::number);
        assert_eq!(line, t.looking.replace('*', &seen).replace('#', &total));
        assert_eq!(reading(Stage::Going, true, now(0, false)), None);
        assert_eq!(reading(Stage::Over, false, now(3, false)), None);
        assert_eq!(
            reading(Stage::Broken, true, now(0, false)).unwrap(),
            t.look_failed
        );
        assert_eq!(unread(now(0, true)), None);
        assert_eq!(unread(now(1, false)).unwrap(), format!(" · {}", t.unread));
        assert!(unread(now(1200, true)).unwrap().contains(t.no_pages));
    }
}
