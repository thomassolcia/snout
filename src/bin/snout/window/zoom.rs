//! O tamanho do texto da lista, que muda sem mexer no do Windows. O campo de busca, os filtros e os menus ficam como estão.

use super::{App, Column, send};
use crate::cells::Look;
use crate::tastes::{NORMAL, Tastes, next_size};
use snout::design::{ROW, SMALL};
use snout::prefs;
use snout::setup::SETTINGS;
use windows_sys::Win32::UI::Controls::{
    ILC_COLOR32, ImageList_Create, ImageList_Destroy, ImageList_GetIconSize, LVM_SETCOLUMNWIDTH,
    LVM_SETIMAGELIST, LVSIL_SMALL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WHEEL_DELTA;

/// O que se pede ao tamanho do texto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Larger,
    Smaller,
    Normal,
}

impl Zoom {
    /// O tamanho que vem depois de `size`, ou `None` se já é ele.
    pub fn from(self, size: u32) -> Option<u32> {
        match self {
            Self::Larger => next_size(size, true),
            Self::Smaller => next_size(size, false),
            Self::Normal => (size != NORMAL).then_some(NORMAL),
        }
    }
}

/// Um passo da roda. O texto cresce até o maior tamanho e, dali em diante, a lista vira miniaturas. O caminho de volta é o mesmo.
fn step(look: Look, size: u32, is_larger: bool) -> (Look, u32) {
    match next_size(size, is_larger) {
        Some(size) if !look.is_grid() => (look, size),
        _ => (look.next(is_larger), size),
    }
}

/// Um tamanho ou uma data que coube na coluna continua cabendo. O nome e a pasta dividem o que sobra, porque os dois crescendo não caberiam na janela.
fn widened<const N: usize>(mut widths: [i32; N], old: u32, new: u32) -> [i32; N] {
    let (old, new) = (old as i32, new as i32);
    for column in Column::ALL {
        if !matches!(column, Column::Name | Column::Folder) {
            let width = &mut widths[column as usize];
            *width = (*width * new + old / 2) / old;
        }
    }
    widths
}

impl App {
    /// Ctrl com a roda do mouse. Um touchpad manda a volta da roda em pedaços.
    pub fn turn(&self, by: i32) {
        let turned = self.wheel.get() + by;
        self.wheel.set(turned % WHEEL_DELTA as i32);
        if turned.abs() >= WHEEL_DELTA as i32 {
            let size = self.tastes.get().text;
            let (look, new) = step(self.look.get(), size, turned > 0);
            self.set_look(look);
            if new != size {
                self.keep_text(new);
            }
        }
    }

    pub fn zoom(&self, how: Zoom) {
        if let Some(size) = how.from(self.tastes.get().text) {
            self.keep_text(size);
        }
    }

    fn keep_text(&self, size: u32) {
        super::warn_if(Tastes::keep_text(SETTINGS, size).is_err());
        prefs::announce();
    }

    /// Refaz a lista com o tamanho de agora, sem tirar da tela o que estava nela.
    pub fn fit_text(&self, old: u32) {
        let first = self.first_shown();
        self.keep_widths();
        let new = self.tastes.get().text;
        self.widths.set(widened(self.widths.get(), old, new));
        self.set_fonts();
        self.fit_rows();
        self.put_widths();
        self.fit_columns();
        self.lay_out();
        self.scroll_to(first);
        super::repaint(self.list);
    }

    /// Dá às colunas as larguras guardadas.
    pub fn put_widths(&self) {
        if self.look.get().is_grid() {
            return;
        }
        for (at, column) in self.columns.borrow().iter().enumerate() {
            let width = self.scale(self.widths.get()[*column as usize]);
            send(self.list, LVM_SETCOLUMNWIDTH, at, width as isize);
        }
    }

    /// A altura das linhas acompanha a do texto, e nunca corta o ícone.
    pub fn fit_rows(&self) {
        let (mut wide, mut tall) = (0, 0);
        // SAFETY: a lista de ícones é do sistema, e a imagem antiga só é apagada depois de trocada.
        unsafe {
            ImageList_GetIconSize(self.images.get(), &mut wide, &mut tall);
            let row = self.scale(ROW) * self.tastes.get().text as i32 / NORMAL as i32;
            let (wide, tall) = (wide + self.scale(SMALL), row.max(tall + 2));
            let spacer = ImageList_Create(wide, tall, ILC_COLOR32, 1, 0);
            send(self.list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, spacer);
            let old = self.spacer.replace(spacer);
            if old != 0 {
                ImageList_Destroy(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roda_passa_pelos_tamanhos_do_texto_e_depois_pelas_miniaturas() {
        let mut at = (Look::Details, NORMAL);
        let mut turns = 0;
        while at != step(at.0, at.1, true) {
            at = step(at.0, at.1, true);
            turns += 1;
        }
        assert_eq!(at, (Look::Huge, 200));
        for _ in 0..turns {
            at = step(at.0, at.1, false);
        }
        assert_eq!(at, (Look::Details, NORMAL));
        // Quem está nas miniaturas não mexe no texto sem ver.
        assert_eq!(step(Look::Medium, 115, false), (Look::Details, 115));
        assert_eq!(step(Look::Details, 80, false), (Look::Details, 80));
    }

    #[test]
    fn colunas_voltam_a_largura_que_tinham() {
        let first = crate::settings::WIDTHS;
        let mut at = (first, NORMAL);
        let mut walk = |is_larger| {
            while let Some(size) = next_size(at.1, is_larger) {
                at = (widened(at.0, at.1, size), size);
                if size == NORMAL {
                    break;
                }
            }
            at.0
        };
        let large = walk(true);
        let size = Column::Size as usize;
        assert!(large[size].abs_diff(first[size] * 2) <= 2, "{large:?}");
        assert_eq!(large[Column::Name as usize], first[Column::Name as usize]);
        assert_eq!(walk(false), first);
    }

    #[test]
    fn pedido_que_nao_muda_nada_e_nenhum() {
        assert_eq!(Zoom::Normal.from(NORMAL), None);
        assert_eq!(Zoom::Normal.from(150), Some(NORMAL));
        assert_eq!(Zoom::Larger.from(200), None);
        assert_eq!(Zoom::Smaller.from(NORMAL), Some(90));
    }
}
