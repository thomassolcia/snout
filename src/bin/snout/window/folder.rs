//! O que a janela deixa para o processo de `picker`: tudo o que precisa de uma pasta escolhida pela pessoa, e os atalhos na área de trabalho.

use super::App;
use crate::actions;
use crate::picker::{self, Purpose, Request};
use snout::panel::explain;
use snout::process::Process;
use snout::protocol::Row;
use snout::text::text;
use std::io;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl App {
    pub fn is_asking(&self) -> bool {
        self.asking.get() != 0
    }

    /// Pergunta por uma pasta por cima de `owner` e volta assim que a pessoa escolhe ou desiste. Se for para levar itens, quem perguntou continua com eles sozinho.
    pub fn ask_folder(
        &self,
        owner: HWND,
        purpose: Purpose,
        count: usize,
        paths: &[Vec<u16>],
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
        };
        self.answer.take();
        let program = std::env::current_exe()?;
        let child = Process::feed(&program, &request.arguments(), &picker::pack(paths))?;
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
        if let Err(error) = self.ask_folder(self.window, purpose, rows.len(), &paths) {
            self.tell(text().failed, &explain(&error));
        }
    }
}
