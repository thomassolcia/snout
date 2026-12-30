//! COM objects, through which Windows hands out shortcuts, Explorer menus and the Recycle Bin.
//!
//! `windows-sys` brings the loose functions of Windows, but not these interfaces, so the methods are called by their position in the table.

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
    /// Receives what a Windows function returned: the result and the address it filled in.
    ///
    /// # Safety
    /// On success `raw` must be a COM object, and the reference becomes owned by this structure.
    pub unsafe fn from(fill: impl FnOnce(*mut This) -> HRESULT) -> io::Result<Self> {
        let mut raw = std::ptr::null_mut();
        check(fill(&mut raw))?;
        if raw.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Self(raw))
    }

    pub fn create(class: &GUID, interface: &GUID) -> io::Result<Self> {
        // SAFETY: the identifiers live through the call, and the object returned is ours.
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

    /// The same object seen through another interface, if it has that one.
    pub fn query(&self, interface: &GUID) -> io::Result<Self> {
        type Query = unsafe extern "system" fn(This, *const GUID, *mut This) -> HRESULT;
        // SAFETY: `QueryInterface` is the first method of every interface.
        unsafe {
            let query: Query = self.method(0);
            Self::from(|out| query(self.0, interface, out))
        }
    }

    /// # Safety
    /// `index` and `F` must be the position and the signature of the method in this interface.
    pub unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: every COM object starts with the address of the method table.
        unsafe { self.0.cast::<*const F>().read().add(index).read() }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `Release` is the third method of every interface, and the object is not used after this.
        unsafe {
            let release: unsafe extern "system" fn(This) -> u32 = self.method(2);
            release(self.0);
        }
    }
}
