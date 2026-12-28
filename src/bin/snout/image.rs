//! Uma imagem pronta para desenhar na grade: uma miniatura ou um ícone.

use snout::com::{Object, This, check};
use std::io;
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BITMAP, BLENDFUNCTION, CreateCompatibleDC, DeleteDC,
    DeleteObject, GetObjectW, HBITMAP, HDC, SelectObject,
};
use windows_sys::Win32::UI::Shell::{
    ILFree, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHSimpleIDListFromPath,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON};
use windows_sys::core::{GUID, HRESULT};

const IMAGE_FACTORY: GUID = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);
/// Os sinais de `IShellItemImageFactory`, do shobjidl_core.h: só o ícone, só a miniatura, e só o que já estiver no cache.
const ICON: i32 = 0x04;
pub const THUMBNAIL: i32 = 0x08;
pub const FROM_CACHE: i32 = 0x10;

pub struct Icon {
    raw: HICON,
    side: i32,
}

// SAFETY: um ícone pertence ao programa inteiro, e só uma thread de cada vez tem este.
unsafe impl Send for Icon {}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: o ícone é nosso e não é usado depois daqui.
        unsafe { DestroyIcon(self.raw) };
    }
}

impl Icon {
    /// `raw` passa a ser desta estrutura.
    pub fn of(raw: HICON, side: i32) -> Option<Self> {
        (!raw.is_null()).then_some(Self { raw, side })
    }

    /// Desenha no pé de `area`.
    fn draw(&self, dc: HDC, area: &RECT) {
        let (side, none) = (self.side, std::ptr::null_mut());
        let left = (area.left + area.right - side) / 2;
        let top = area.bottom - side;
        // SAFETY: o ícone vive durante a chamada.
        unsafe { DrawIconEx(dc, left, top, self.raw, side, side, 0, none, DI_NORMAL) };
    }
}
/// O que aparece em cima do nome.
pub enum Image {
    Picture(Picture),
    Icon(Icon),
}

impl Image {
    pub fn draw(&self, dc: HDC, area: &RECT) {
        match self {
            Self::Picture(picture) => picture.draw(dc, area),
            Self::Icon(icon) => icon.draw(dc, area),
        }
    }
}

/// Uma miniatura pronta para desenhar.
pub struct Picture {
    bitmap: HBITMAP,
    pub wide: i32,
    pub tall: i32,
    has_alpha: bool,
}

// SAFETY: uma imagem do GDI pertence ao programa inteiro, e só uma thread de cada vez tem esta.
unsafe impl Send for Picture {}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: a imagem é nossa e não está em nenhuma folha: `draw` devolve a de antes.
        unsafe { DeleteObject(self.bitmap) };
    }
}

impl Picture {
    pub fn of(bitmap: HBITMAP) -> Option<Self> {
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        // SAFETY: a estrutura tem o tamanho informado e só é preenchida.
        let read = unsafe { GetObjectW(bitmap, size, (&raw mut info).cast()) };
        let mut picture = Self {
            bitmap,
            wide: info.bmWidth,
            tall: info.bmHeight.abs(),
            has_alpha: false,
        };
        if read == 0 || picture.wide <= 0 || picture.tall <= 0 {
            return None;
        }
        if info.bmBitsPixel == 32 && !info.bmBits.is_null() {
            let many = picture.wide as usize * picture.tall as usize;
            // SAFETY: com 32 bits por ponto as linhas não têm sobra, e o Windows garante os pontos enquanto a imagem existir.
            let points = unsafe { std::slice::from_raw_parts_mut(info.bmBits.cast::<u32>(), many) };
            // Há quem deixe a transparência zerada em vez de cheia, e a imagem sumiria se ela fosse levada a sério.
            picture.has_alpha = points.iter().any(|p| p >> 24 != 0);
            if picture.has_alpha {
                discount(points);
            }
        }
        Some(picture)
    }

    /// A miniatura ou o ícone de um arquivo, feito pelo Explorer. O caminho termina em zero.
    pub fn of_file(path: &[u16], side: i32, how: i32) -> io::Result<Self> {
        let none = std::ptr::null_mut();
        // SAFETY: o caminho termina em zero, e o objeto devolvido é nosso.
        let factory = unsafe {
            Object::from(|o| SHCreateItemFromParsingName(path.as_ptr(), none, &IMAGE_FACTORY, o))
        };
        Self::ask(&factory?, side, how)
    }

    /// O ícone que o Explorer daria a um arquivo com este nome, que não precisa existir.
    pub fn icon_of(name: &[u16], side: i32) -> io::Result<Self> {
        // SAFETY: o nome termina em zero, e o endereço é solto depois de usado.
        let factory = unsafe {
            let place = SHSimpleIDListFromPath(name.as_ptr());
            if place.is_null() {
                return Err(io::ErrorKind::NotFound.into());
            }
            let factory = Object::from(|o| SHCreateItemFromIDList(place, &IMAGE_FACTORY, o));
            ILFree(place);
            factory
        };
        Self::ask(&factory?, side, ICON)
    }

    fn ask(factory: &Object, side: i32, how: i32) -> io::Result<Self> {
        type GetImage = unsafe extern "system" fn(This, SIZE, i32, *mut HBITMAP) -> HRESULT;
        let mut bitmap = std::ptr::null_mut();
        let size = SIZE { cx: side, cy: side };
        // SAFETY: `GetImage` é o único método de IShellItemImageFactory, logo depois dos três de todo objeto. A imagem devolvida é nossa.
        unsafe {
            let get: GetImage = factory.method(3);
            check(get(factory.raw(), size, how, &mut bitmap))?;
        }
        if bitmap.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Self::of(bitmap).ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    /// Desenha no pé de `area`, para uma imagem deitada não ficar longe do nome.
    fn draw(&self, dc: HDC, area: &RECT) {
        let left = (area.left + area.right - self.wide) / 2;
        let top = area.bottom - self.tall;
        let how = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: if self.has_alpha {
                AC_SRC_ALPHA as u8
            } else {
                0
            },
        };
        // SAFETY: a folha de apoio é criada e desfeita aqui, com a imagem de antes de volta no lugar.
        unsafe {
            let from = CreateCompatibleDC(dc);
            let old = SelectObject(from, self.bitmap);
            let (wide, tall) = (self.wide, self.tall);
            AlphaBlend(dc, left, top, wide, tall, from, 0, 0, wide, tall, how);
            SelectObject(from, old);
            DeleteDC(from);
        }
    }
}

/// O desenho do Windows espera as cores já multiplicadas pela transparência. Quase toda miniatura vem assim, mas quem as faz são vários programas, e nem todos seguem isso.
fn discount(points: &mut [u32]) {
    let channels = |p: u32| [p & 0xFF, p >> 8 & 0xFF, p >> 16 & 0xFF];
    let is_ready = |p: &u32| channels(*p).iter().all(|c| *c <= p >> 24);
    if points.iter().all(is_ready) {
        return;
    }
    for point in points {
        let alpha = *point >> 24;
        let [blue, green, red] = channels(*point).map(|c| (c * alpha + 127) / 255);
        *point = alpha << 24 | red << 16 | green << 8 | blue;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use snout::pipe::wide;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, GetDC, GetPixel,
        ReleaseDC,
    };
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    /// O COM desta thread, enquanto o teste durar. Precisa ser a primeira variável, para ser a última a sair.
    pub struct Com;

    impl Com {
        pub fn start() -> Self {
            // SAFETY: o COM é desligado na mesma thread, pelo `drop`.
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            Self
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: tudo o que era do COM já foi solto.
            unsafe { CoUninitialize() };
        }
    }

    pub fn painted(wide: i32, tall: i32, point: u32) -> Picture {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: tall,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let none = std::ptr::null_mut();
        let mut points = std::ptr::null_mut();
        // SAFETY: a imagem tem o tamanho pedido, e só os pontos dela são escritos.
        unsafe {
            let bitmap = CreateDIBSection(none, &info, DIB_RGB_COLORS, &mut points, none, 0);
            let many = (wide * tall) as usize;
            std::slice::from_raw_parts_mut(points.cast::<u32>(), many).fill(point);
            Picture::of(bitmap).unwrap()
        }
    }

    #[test]
    fn transparencia_zerada_nao_apaga_a_imagem() {
        // SAFETY: a folha e a imagem de fundo são criadas e desfeitas aqui.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let paper = painted(20, 20, 0xFF20_2020);
            let old = SelectObject(dc, paper.bitmap);
            let area = RECT {
                left: 0,
                top: 0,
                right: 20,
                bottom: 20,
            };
            // Sem transparência nenhuma, só com a cor.
            painted(10, 10, 0x0000_00FF).draw(dc, &area);
            assert_eq!(GetPixel(dc, 10, 10), 0xFF_0000);
            assert_eq!(GetPixel(dc, 2, 2), 0x20_2020);
            // Meio transparente deixa ver o fundo.
            painted(10, 10, 0x8000_0080).draw(dc, &area);
            assert_ne!(GetPixel(dc, 10, 10), 0x80_0000);
            // A mesma cor sem a transparência já descontada, como vem o ícone de um programa. Somada assim ela passaria de 255 e viraria outra.
            painted(20, 20, 0xFF20_2020).draw(dc, &area);
            painted(10, 10, 0x80FF_FFFF).draw(dc, &area);
            let red = GetPixel(dc, 10, 10) & 0xFF;
            assert!((0x8C..0x94).contains(&red), "{red:#x}");
            SelectObject(dc, old);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }

    /// Sem isto, um tipo cujo ícone o programa desenha na hora aparecia com o de 32 pixels esticado.
    #[test]
    fn icone_feito_pelo_explorer_vem_no_tamanho_pedido() {
        let _com = Com::start();
        for side in [64, 96, 128] {
            let icon = Picture::icon_of(&wide("C:\\x.txt"), side).unwrap();
            assert_eq!((icon.wide, icon.tall), (side, side));
        }
    }
}
