//! An image ready to draw in the grid: a thumbnail or an icon.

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
/// The flags of `IShellItemImageFactory`, from shobjidl_core.h: only the icon, only the thumbnail, and only what is already in the cache.
const ICON: i32 = 0x04;
pub const THUMBNAIL: i32 = 0x08;
pub const FROM_CACHE: i32 = 0x10;

pub struct Icon {
    raw: HICON,
    side: i32,
}

// SAFETY: an icon belongs to the whole program, and only one thread at a time has this one.
unsafe impl Send for Icon {}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon is ours and is not used after this point.
        unsafe { DestroyIcon(self.raw) };
    }
}

impl Icon {
    /// `raw` now belongs to this structure.
    pub fn of(raw: HICON, side: i32) -> Option<Self> {
        (!raw.is_null()).then_some(Self { raw, side })
    }

    /// Draws at the bottom of `area`.
    fn draw(&self, dc: HDC, area: &RECT) {
        let (side, none) = (self.side, std::ptr::null_mut());
        let left = (area.left + area.right - side) / 2;
        let top = area.bottom - side;
        // SAFETY: the icon lives during the call.
        unsafe { DrawIconEx(dc, left, top, self.raw, side, side, 0, none, DI_NORMAL) };
    }
}
/// What appears above the name.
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

    /// Draws in the middle of `area`. An image larger than it is shrunk, and a smaller one stays at its size.
    pub fn draw_inside(&self, dc: HDC, area: &RECT) {
        let (wide, tall) = match self {
            Self::Picture(picture) => (picture.wide, picture.tall),
            Self::Icon(icon) => (icon.side, icon.side),
        };
        let (wide, tall) = fit(
            (wide, tall),
            (area.right - area.left, area.bottom - area.top),
        );
        let left = (area.left + area.right - wide) / 2;
        let top = (area.top + area.bottom - tall) / 2;
        match self {
            Self::Picture(picture) => picture.stretch(dc, left, top, wide, tall),
            Self::Icon(icon) => icon.draw(
                dc,
                &RECT {
                    bottom: top + tall,
                    ..*area
                },
            ),
        }
    }
}

/// The size of an image so that it fits in `room` without growing or changing proportion.
fn fit((wide, tall): (i32, i32), room: (i32, i32)) -> (i32, i32) {
    let much = (room.0 as f32 / wide as f32).min(room.1 as f32 / tall as f32);
    if much >= 1.0 {
        return (wide, tall);
    }
    let side = |n: i32| (n as f32 * much).round().max(1.0) as i32;
    (side(wide), side(tall))
}

pub fn square(side: i32) -> SIZE {
    SIZE { cx: side, cy: side }
}

/// A thumbnail ready to draw.
pub struct Picture {
    bitmap: HBITMAP,
    pub wide: i32,
    pub tall: i32,
    has_alpha: bool,
}

// SAFETY: a GDI image belongs to the whole program, and only one thread at a time has this one.
unsafe impl Send for Picture {}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: the image is ours and is not selected into any device context: `draw` puts the previous one back.
        unsafe { DeleteObject(self.bitmap) };
    }
}

impl Picture {
    pub fn of(bitmap: HBITMAP) -> Option<Self> {
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        // SAFETY: the structure has the size given and is only written to.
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
            // SAFETY: with 32 bits per pixel the rows have no padding, and Windows guarantees the pixels while the image exists.
            let points = unsafe { std::slice::from_raw_parts_mut(info.bmBits.cast::<u32>(), many) };
            // Some leave the transparency zeroed instead of full, and the image would disappear if it were taken seriously.
            picture.has_alpha = points.iter().any(|p| p >> 24 != 0);
            if picture.has_alpha {
                discount(points);
            }
        }
        Some(picture)
    }

    /// The thumbnail or icon of a file, made by Explorer, at whatever size fits in `room`. The path is zero-terminated.
    pub fn of_file(path: &[u16], room: SIZE, how: i32) -> io::Result<Self> {
        let none = std::ptr::null_mut();
        // SAFETY: the path is zero-terminated, and the returned object is ours.
        let factory = unsafe {
            Object::from(|o| SHCreateItemFromParsingName(path.as_ptr(), none, &IMAGE_FACTORY, o))
        };
        Self::ask(&factory?, room, how)
    }

    /// The icon Explorer would give a file with this name, which does not need to exist.
    pub fn icon_of(name: &[u16], side: i32) -> io::Result<Self> {
        // SAFETY: the name is zero-terminated, and the address is freed after use.
        let factory = unsafe {
            let place = SHSimpleIDListFromPath(name.as_ptr());
            if place.is_null() {
                return Err(io::ErrorKind::NotFound.into());
            }
            let factory = Object::from(|o| SHCreateItemFromIDList(place, &IMAGE_FACTORY, o));
            ILFree(place);
            factory
        };
        Self::ask(&factory?, square(side), ICON)
    }

    fn ask(factory: &Object, room: SIZE, how: i32) -> io::Result<Self> {
        type GetImage = unsafe extern "system" fn(This, SIZE, i32, *mut HBITMAP) -> HRESULT;
        let mut bitmap = std::ptr::null_mut();
        // SAFETY: `GetImage` is the only method of IShellItemImageFactory, right after the three of every object. The returned image is ours.
        unsafe {
            let get: GetImage = factory.method(3);
            check(get(factory.raw(), room, how, &mut bitmap))?;
        }
        if bitmap.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Self::of(bitmap).ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    /// Draws at the bottom of `area`, so a wide image does not end up far from the name.
    fn draw(&self, dc: HDC, area: &RECT) {
        let left = (area.left + area.right - self.wide) / 2;
        let top = area.bottom - self.tall;
        self.stretch(dc, left, top, self.wide, self.tall);
    }

    fn stretch(&self, dc: HDC, left: i32, top: i32, to_wide: i32, to_tall: i32) {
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
        // SAFETY: the backing device context is created and destroyed here, with the previous image back in place.
        unsafe {
            let from = CreateCompatibleDC(dc);
            let old = SelectObject(from, self.bitmap);
            let (wide, tall) = (self.wide, self.tall);
            AlphaBlend(dc, left, top, to_wide, to_tall, from, 0, 0, wide, tall, how);
            SelectObject(from, old);
            DeleteDC(from);
        }
    }
}

/// The Windows drawing expects the colors already multiplied by the transparency. Almost every thumbnail comes that way, but several programs make them, and not all follow this.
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
    /// The COM of this thread, for as long as the test lasts. It has to be the first variable, so it is the last one to go.
    pub struct Com;

    impl Com {
        pub fn start() -> Self {
            // SAFETY: COM is uninitialized on the same thread, by `drop`.
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            Self
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: everything from COM has already been released.
            unsafe { CoUninitialize() };
        }
    }

    impl Picture {
        /// The color of the middle pixel, with blue first.
        pub fn middle(&self) -> u32 {
            // SAFETY: the device context is created and destroyed here.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let old = SelectObject(dc, self.bitmap);
                let color = GetPixel(dc, self.wide / 2, self.tall / 2);
                SelectObject(dc, old);
                DeleteDC(dc);
                color
            }
        }
    }

    #[test]
    fn large_image_shrinks_and_a_small_one_stays_as_is() {
        assert_eq!(fit((400, 200), (100, 100)), (100, 50));
        assert_eq!(fit((200, 400), (100, 100)), (50, 100));
        assert_eq!(fit((16, 16), (100, 100)), (16, 16));
        // A very elongated image does not disappear.
        assert_eq!(fit((5000, 2), (100, 100)), (100, 1));
        let sheet = painted(100, 100, 0xFF00_0000);
        // SAFETY: the device context is created and destroyed here.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let old = SelectObject(dc, sheet.bitmap);
            let area = RECT {
                left: 20,
                top: 20,
                right: 80,
                bottom: 80,
            };
            let picture = Image::Picture(painted(600, 300, 0xFF00_00FF));
            picture.draw_inside(dc, &area);
            let blue = [(50, 50), (21, 50), (50, 36)].map(|(x, y)| GetPixel(dc, x, y));
            let black = [(50, 30), (10, 50), (50, 70)].map(|(x, y)| GetPixel(dc, x, y));
            SelectObject(dc, old);
            DeleteDC(dc);
            assert_eq!((blue, black), ([0xFF_0000; 3], [0; 3]));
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
        // SAFETY: the image has the requested size, and only its pixels are written.
        unsafe {
            let bitmap = CreateDIBSection(none, &info, DIB_RGB_COLORS, &mut points, none, 0);
            let many = (wide * tall) as usize;
            std::slice::from_raw_parts_mut(points.cast::<u32>(), many).fill(point);
            Picture::of(bitmap).unwrap()
        }
    }

    #[test]
    fn zeroed_transparency_does_not_erase_the_image() {
        // SAFETY: the device context and the background image are created and destroyed here.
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
            // With no transparency at all, only the color.
            painted(10, 10, 0x0000_00FF).draw(dc, &area);
            assert_eq!(GetPixel(dc, 10, 10), 0xFF_0000);
            assert_eq!(GetPixel(dc, 2, 2), 0x20_2020);
            // Half transparent lets the background show through.
            painted(10, 10, 0x8000_0080).draw(dc, &area);
            assert_ne!(GetPixel(dc, 10, 10), 0x80_0000);
            // The same color without the transparency already applied, as a program's icon comes. Added like that it would go past 255 and turn into another.
            painted(20, 20, 0xFF20_2020).draw(dc, &area);
            painted(10, 10, 0x80FF_FFFF).draw(dc, &area);
            let red = GetPixel(dc, 10, 10) & 0xFF;
            assert!((0x8C..0x94).contains(&red), "{red:#x}");
            SelectObject(dc, old);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }

    /// Without this, a type whose icon the program draws on the fly showed up with the 32 pixel one stretched.
    #[test]
    fn icon_made_by_explorer_comes_in_the_requested_size() {
        let _com = Com::start();
        for side in [64, 96, 128] {
            let icon = Picture::icon_of(&wide("C:\\x.txt"), side).unwrap();
            assert_eq!((icon.wide, icon.tall), (side, side));
        }
    }
}
