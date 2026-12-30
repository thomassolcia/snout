//! Objetos COM, por onde o Windows entrega atalhos, menus do Explorer e a Lixeira.
//!
//! O `windows-sys` traz as funções soltas do Windows, mas não estas interfaces, então os métodos são chamados pela posição na tabela.

use std::ffi::c_void;
use std::io;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_sys::core::{GUID, HRESULT};

pub type This = *mut c_void;

pub struct Object(This);

pub fn check(result: HRESULT) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::from_raw_os_error(result))
    } else {
        Ok(())
    }
}

impl Object {
    /// Recebe o que uma função do Windows devolveu: o resultado e o endereço que ela preencheu.
    ///
    /// # Safety
    /// Em caso de sucesso `raw` precisa ser um objeto COM, e a referência passa a ser desta estrutura.
    pub unsafe fn from(fill: impl FnOnce(*mut This) -> HRESULT) -> io::Result<Self> {
        let mut raw = std::ptr::null_mut();
        check(fill(&mut raw))?;
        if raw.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Self(raw))
    }

    pub fn create(class: &GUID, interface: &GUID) -> io::Result<Self> {
        // SAFETY: os identificadores vivem durante a chamada, e o objeto devolvido é nosso.
        unsafe {
            Self::from(|out| {
                CoCreateInstance(
                    class,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    interface,
                    out,
                )
            })
        }
    }

    pub fn raw(&self) -> This {
        self.0
    }

    /// O mesmo objeto visto por outra interface, se ele tiver essa.
    pub fn query(&self, interface: &GUID) -> io::Result<Self> {
        type Query = unsafe extern "system" fn(This, *const GUID, *mut This) -> HRESULT;
        // SAFETY: `QueryInterface` é o primeiro método de toda interface.
        unsafe {
            let query: Query = self.method(0);
            Self::from(|out| query(self.0, interface, out))
        }
    }

    /// # Safety
    /// `index` e `F` precisam ser a posição e a assinatura do método nesta interface.
    pub unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: todo objeto COM começa pelo endereço da tabela de métodos.
        unsafe { self.0.cast::<*const F>().read().add(index).read() }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `Release` é o terceiro método de toda interface, e o objeto não é usado depois daqui.
        unsafe {
            let release: unsafe extern "system" fn(This) -> u32 = self.method(2);
            release(self.0);
        }
    }
}
