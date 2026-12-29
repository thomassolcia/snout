//! O que a janela deixa para o processo de `picker`: tudo o que precisa de uma pasta escolhida pela pessoa, os atalhos na área de trabalho e a lista que vai para um arquivo.

use super::App;
use crate::actions;
use crate::export::{self, List};
use crate::format::Local;
use crate::picker::{self, Purpose, Request};
use snout::panel::explain;
use snout::process::Process;
use snout::protocol::{PIPE, Row};
use snout::text::{Text, text};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl App {
    /// Quem responde às buscas desta janela.
    fn pipe(&self) -> String {
        let shelf = self.shelf.as_ref();
        shelf.map_or(PIPE, |shelf| &shelf.pipe).to_owned()
    }

    pub fn is_asking(&self) -> bool {
        self.asking.get() != 0
    }

    /// Pergunta por uma pasta, ou por um arquivo novo, por cima de `owner` e volta assim que a pessoa escolhe ou desiste. Quem perguntou continua sozinho com o que houver em `data`.
    pub fn ask_folder(
        &self,
        owner: HWND,
        purpose: Purpose,
        count: usize,
        data: &[u8],
    ) -> io::Result<Option<PathBuf>> {
        let start = |program: &Path, arguments: &str| Process::feed(program, arguments, data);
        self.ask_with(owner, purpose, count, start)
    }

    /// O mesmo, com o processo aberto por `start`.
    fn ask_with(
        &self,
        owner: HWND,
        purpose: Purpose,
        count: usize,
        start: impl FnOnce(&Path, &str) -> io::Result<Process>,
    ) -> io::Result<Option<PathBuf>> {
        // O seletor apaga a janela quando aparece, mas até lá passa um instante, e o mesmo comando pode vir de novo.
        if self.is_asking() {
            return Ok(None);
        }
        let request = Request {
            purpose,
            count,
            reply: self.window,
            owner,
            pipe: self.pipe(),
        };
        self.answer.take();
        let program = std::env::current_exe()?;
        let child = start(&program, &request.arguments())?;
        self.asking.set(child.id);
        let result = self.wait(&child);
        self.asking.set(0);
        result
    }

    /// Espera o processo sem deixar de atender o Windows: a janela dele pertence a uma nossa, e as duas travariam juntas.
    fn wait(&self, child: &Process) -> io::Result<Option<PathBuf>> {
        let handle = child.raw();
        let mut message = MSG::default();
        loop {
            // Antes de olhar a resposta, porque ele pode responder e terminar entre uma coisa e outra.
            let ended = child.result();
            if let Some(folder) = self.answer.take() {
                return Ok(Some(folder));
            }
            match ended {
                None => {}
                Some(ERROR_CANCELLED) => return Ok(None),
                Some(code) => return Err(io::Error::from_raw_os_error(code as i32)),
            }
            // SAFETY: o identificador vale enquanto `child` existir, e a estrutura só é preenchida e repassada.
            unsafe {
                MsgWaitForMultipleObjects(1, &handle, 0, INFINITE, QS_ALLINPUT);
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if message.message == WM_QUIT {
                        child.end();
                        // O aviso de encerrar chega uma vez só, e quem está esperando por baixo também precisa dele.
                        PostQuitMessage(0);
                        return Ok(None);
                    }
                    DispatchMessageW(&message);
                }
            }
        }
    }

    /// Guarda a resposta, se ela veio do processo que está perguntando agora. Devolve se guardou.
    pub fn folder_sent(&self, from: WPARAM, l: LPARAM) -> bool {
        if !self.is_asking() || from != self.asking.get() as usize {
            return false;
        }
        // SAFETY: quem chama está atendendo um WM_COPYDATA.
        let folder = unsafe { picker::answered(l) };
        let is_good = folder.is_some();
        // O que o Explorer perguntar durante a cópia é do outro processo, e sem isto ficaria atrás desta janela.
        // SAFETY: a chamada só recebe o número do processo.
        unsafe { AllowSetForegroundWindow(self.asking.get()) };
        self.answer.replace(folder);
        is_good
    }

    /// Cria um atalho para cada item na área de trabalho. O aviso de que ficaram prontos chega depois, em `LINKED`.
    pub fn link(&self, rows: &[Row]) {
        let request = Request {
            purpose: Purpose::Link,
            count: rows.len(),
            reply: self.window,
            owner: self.window,
            pipe: self.pipe(),
        };
        let paths = picker::pack(&actions::paths(rows));
        let child = std::env::current_exe()
            .and_then(|program| Process::feed(&program, &request.arguments(), &paths));
        match child {
            // Se a área de trabalho não aceitar, quem explica é o Explorer, e sem isto a explicação ficaria atrás desta janela.
            // SAFETY: a chamada só recebe o número do processo.
            Ok(child) => _ = unsafe { AllowSetForegroundWindow(child.id) },
            Err(error) => self.tell(text().failed, &explain(&error)),
        }
    }

    /// Copia ou move os itens para uma pasta que a pessoa escolhe.
    pub fn transfer(&self, purpose: Purpose, rows: &[Row]) {
        let paths = if purpose == Purpose::Move {
            actions::paths(actions::outermost(rows))
        } else {
            actions::paths(rows)
        };
        let paths = picker::pack(&paths);
        if let Err(error) = self.ask_folder(self.window, purpose, rows.len(), &paths) {
            self.tell(text().failed, &explain(&error));
        }
    }

    /// Pergunta qual lista guardada abrir. Ela aparece em outra janela, de um processo só dela.
    pub fn open_list(&self) {
        let opened = self
            .ask_folder(self.window, Purpose::List, 0, &[])
            .and_then(|path| {
                let Some(path) = path else { return Ok(()) };
                super::open_program(&format!("-filelist \"{}\"", path.display()))
            });
        if let Err(error) = opened {
            self.tell(text().list_failed, &explain(&error));
        }
    }

    /// Guarda num arquivo os itens escolhidos, se forem mais de um, ou a lista inteira. Um só costuma ser o resto de um clique, e o título da pergunta diz quantos vão.
    pub fn export(&self) {
        // Com uma busca a caminho, o que está na tela ainda é da anterior.
        if self.view.borrow().serial != self.serial.get() {
            return;
        }
        self.settle();
        let (total, many) = (
            self.view.borrow().total,
            self.selection.borrow().items.len(),
        );
        if total == 0 {
            return super::warn_if(true);
        }
        let head = export::head(&self.shown_extras());
        let is_kept = self.view.borrow().is_kept;
        let asked = if many > 1 && many < total {
            match self.chosen_rows() {
                Ok(rows) => {
                    let data = [head, List::These(rows).pack()].concat();
                    self.ask_folder(self.window, Purpose::Export, many as usize, &data)
                }
                Err(trouble) => return self.explain(trouble),
            }
        } else if is_kept {
            // Fazer a busca de novo do outro lado leria todos os arquivos outra vez. As linhas saem da lista que está na tela.
            let (helper, list) = (self.client.helper(), self.view.borrow().list);
            let start = |program: &Path, arguments: &str| {
                Process::pour(program, arguments, move |mut to| {
                    // Se a pessoa desistir ou a lista mudar no meio, o outro lado percebe que falta um pedaço.
                    _ = to.write_all(&head);
                    _ = export::send(to, total, |range| helper.rows(list, range));
                })
            };
            self.ask_with(self.window, Purpose::Export, total as usize, start)
        } else {
            let data = [head, List::Whole(self.client.asked()).pack()].concat();
            self.ask_folder(self.window, Purpose::Export, total as usize, &data)
        };
        match asked {
            Ok(None) => {}
            Ok(Some(_)) => self.hold(text().exporting.to_owned()),
            Err(error) => self.tell(text().export_failed, &explain(&error)),
        }
    }

    /// A exportação leu mais alguns itens. O rodapé conta quantos, a não ser que a pessoa já esteja vendo outra coisa nele. Devolve se é para parar.
    pub fn exporting(&self, done: usize, total: usize) -> bool {
        let is_over = self.export_state.get() == Some(true);
        if !is_over {
            self.export_state.set(Some(false));
            if self.is_saying.get() {
                self.hold(export_line(text(), Local::current(), done, total));
            }
        }
        is_over
    }

    pub fn stop_exporting(&self) {
        // Sem nenhuma em andamento, isto pararia a próxima.
        if self.export_state.get().is_some() {
            self.export_state.set(Some(true));
        }
    }
}

fn export_line(t: &Text, local: &Local, done: usize, total: usize) -> String {
    let line = t
        .exporting_columns
        .replacen('*', &local.count(done as u64), 1);
    line.replacen('*', &local.count(total as u64), 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn andamento_diz_quantos_foram_e_quantos_sao() {
        for t in BOTH {
            let line = export_line(t, Local::current(), 7, 93);
            let (at, all) = (line.find('7').unwrap(), line.find("93").unwrap());
            assert!(at < all && !line.contains('*'), "{line}");
        }
    }
}
