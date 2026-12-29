//! Uma página de um PDF, desenhada pelo leitor que já vem no Windows.
//!
//! O visualizador que o Explorer usa é o do Edge: abre um navegador escondido, segura o arquivo e recusa o que foi baixado da internet. Aqui a página vira uma imagem, e o arquivo é fechado em seguida.
//!
//! O desenho acontece num processo que existe só para isso. O leitor do Windows liga a placa de vídeo e deixa uns 75 MB ocupados até o programa fechar, quase vinte vezes o que a janela de busca usa.

use crate::actions::bytes_of;
use crate::image::Picture;
use snout::com::{Object, This, check};
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, STGM_READ, STGM_SHARE_DENY_NONE,
};
use windows_sys::Win32::UI::Shell::{SHCreateMemStream, SHCreateStreamOnFileEx};
use windows_sys::core::{GUID, HRESULT};

const DOCUMENTS: GUID = GUID::from_u128(0x433a0b5f_c007_4788_90f2_08143d922599);
const OPTIONS: GUID = GUID::from_u128(0x3c98056f_b7cf_4c29_9a04_52d90267f425);
const RANDOM_STREAM: GUID = GUID::from_u128(0x905a0fe1_bc53_11df_8c49_001e4fc686da);
const ASYNC_INFO: GUID = GUID::from_u128(0x00000036_0000_0000_c000_000000000046);
/// A imagem sai sem compactar, que é como vamos usá-la.
const BMP: GUID = GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782);

/// O que faz o programa desenhar uma página em vez de abrir a janela.
pub const ARGUMENT: &str = "--page";
/// Um PDF quebrado pode prender o leitor do Windows para sempre.
const PATIENCE: Duration = Duration::from_secs(10);

/// Uma página desenhada, a posição dela, contando do zero, e quantas há.
pub struct Page {
    pub picture: Picture,
    pub at: u32,
    pub count: u32,
}

/// Pede a página `at`, ou a última se não houver tantas, do tamanho que couber em `wide` por `tall`. O caminho vem sem o zero do fim.
pub fn page(path: &[u16], at: u32, wide: i32, tall: i32) -> io::Result<Page> {
    let mut child = Command::new(std::env::current_exe()?)
        .args([ARGUMENT, &at.to_string()])
        .args([wide, tall].map(|n| n.to_string()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // O caminho vai pela entrada, porque pode ter letras que a linha de comando não aceita. Ela fecha no fim desta conta, e é isso que faz o outro lado começar.
    let sent = child
        .stdin
        .take()
        .map(|mut to| to.write_all(&bytes_of(path)));
    let done = child.wait_with_output()?;
    sent.transpose()?;
    read(&done.stdout).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// O outro lado de [`page`]: desenha e escreve na saída a posição, o total e a imagem.
pub fn answer(words: impl Iterator<Item = String>) -> io::Result<()> {
    let numbers: Vec<i32> = words.map_while(|word| word.parse().ok()).collect();
    let (at, wide, tall) = match numbers[..] {
        [at, wide, tall] if at >= 0 && wide > 0 && tall > 0 => (at, wide, tall),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let mut path = Vec::new();
    io::stdin().read_to_end(&mut path)?;
    let pairs = path.as_chunks().0.iter();
    let mut path: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
    path.push(0);
    // Sem uma thread que atenda mensagens, o leitor do Windows só funciona neste modo.
    // SAFETY: a chamada só prepara esta thread, que termina com o processo.
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
    let done = draw(&path, at as u32, wide, tall)?;
    io::stdout().write_all(&done)
}

fn read(answer: &[u8]) -> Option<Page> {
    let (at, rest) = answer.split_first_chunk()?;
    let (count, image) = rest.split_first_chunk()?;
    Some(Page {
        picture: picture(image)?,
        at: u32::from_le_bytes(*at),
        count: u32::from_le_bytes(*count),
    })
}

// O `windows-sys` não traz esta parte do Windows.
#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn RoGetActivationFactory(class: This, interface: *const GUID, out: *mut This) -> HRESULT;
    fn RoActivateInstance(class: This, out: *mut This) -> HRESULT;
    fn WindowsCreateString(units: *const u16, len: u32, out: *mut This) -> HRESULT;
    fn WindowsDeleteString(text: This) -> HRESULT;
}
#[link(name = "shcore", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateRandomAccessStreamOverStream(
        stream: This,
        options: i32,
        interface: *const GUID,
        out: *mut This,
    ) -> HRESULT;
}

type Give = unsafe extern "system" fn(This, *mut This) -> HRESULT;

/// Chama `job` com o nome da classe no formato que o Windows pede aqui.
fn with_class(name: &str, job: impl FnOnce(This) -> io::Result<Object>) -> io::Result<Object> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let mut text = std::ptr::null_mut();
    // SAFETY: o texto tem o tamanho informado, e só é solto depois de usado.
    unsafe {
        check(WindowsCreateString(
            units.as_ptr(),
            units.len() as u32,
            &mut text,
        ))?;
        let done = job(text);
        WindowsDeleteString(text);
        done
    }
}

/// O mesmo conteúdo, na interface de leitura que o leitor de PDF entende.
fn random(stream: &Object) -> io::Result<Object> {
    // SAFETY: `stream` é um IStream vivo durante a chamada, e o objeto devolvido é nosso.
    unsafe {
        Object::from(|out| CreateRandomAccessStreamOverStream(stream.raw(), 0, &RANDOM_STREAM, out))
    }
}

/// Espera uma tarefa do Windows acabar.
fn wait(task: &Object) -> io::Result<()> {
    type Get = unsafe extern "system" fn(This, *mut i32) -> HRESULT;
    type Cancel = unsafe extern "system" fn(This) -> HRESULT;
    let info = task.query(&ASYNC_INFO)?;
    let limit = Instant::now() + PATIENCE;
    // SAFETY: as posições são as de IAsyncInfo no asyncinfo.h: Status 7, ErrorCode 8 e Cancel 9.
    unsafe {
        let (status, error): (Get, Get) = (info.method(7), info.method(8));
        loop {
            let mut now = 0;
            check(status(info.raw(), &mut now))?;
            match now {
                0 if Instant::now() < limit => std::thread::sleep(Duration::from_millis(2)),
                0 => {
                    let cancel: Cancel = info.method(9);
                    cancel(info.raw());
                    return Err(io::ErrorKind::TimedOut.into());
                }
                1 => return Ok(()),
                _ => {
                    let mut why = 0;
                    check(error(info.raw(), &mut why))?;
                    check(why)?;
                    return Err(io::ErrorKind::Interrupted.into());
                }
            }
        }
    }
}

/// Desenha a página e devolve a resposta que [`read`] entende. O caminho termina em zero.
fn draw(path: &[u16], at: u32, wide: i32, tall: i32) -> io::Result<Vec<u8>> {
    #[repr(C)]
    #[derive(Default)]
    struct Size {
        wide: f32,
        tall: f32,
    }
    type Load = unsafe extern "system" fn(This, This, *mut This) -> HRESULT;
    type Count = unsafe extern "system" fn(This, *mut u32) -> HRESULT;
    type Page = unsafe extern "system" fn(This, u32, *mut This) -> HRESULT;
    type Measure = unsafe extern "system" fn(This, *mut Size) -> HRESULT;
    type SetSide = unsafe extern "system" fn(This, u32) -> HRESULT;
    type SetFormat = unsafe extern "system" fn(This, GUID) -> HRESULT;
    type Render = unsafe extern "system" fn(This, This, This, *mut This) -> HRESULT;
    // SAFETY: as posições são as do windows.data.pdf.h, contando os seis métodos que todo objeto destes tem antes: LoadFromStreamAsync 8; GetPage 6 e PageCount 7; RenderWithOptionsToStreamAsync 7 e Size 10; DestinationWidth 9, DestinationHeight 11 e BitmapEncoderId 17. O resultado de uma tarefa fica na posição 8. O caminho termina em zero, e todos os objetos vivem até o fim.
    unsafe {
        let file = Object::from(|out| {
            let how = STGM_READ | STGM_SHARE_DENY_NONE;
            SHCreateStreamOnFileEx(path.as_ptr(), how, 0, 0, std::ptr::null_mut(), out)
        })?;
        let source = random(&file)?;
        let documents = with_class("Windows.Data.Pdf.PdfDocument", |name| {
            Object::from(|out| RoGetActivationFactory(name, &DOCUMENTS, out))
        })?;
        let load: Load = documents.method(8);
        let task = Object::from(|out| load(documents.raw(), source.raw(), out))?;
        wait(&task)?;
        let result: Give = task.method(8);
        let document = Object::from(|out| result(task.raw(), out))?;

        let (mut count, mut size) = (0, Size::default());
        let get_count: Count = document.method(7);
        check(get_count(document.raw(), &mut count))?;
        let at = at.min(count.saturating_sub(1));
        let get_page: Page = document.method(6);
        let page = Object::from(|out| get_page(document.raw(), at, out))?;
        let measure: Measure = page.method(10);
        check(measure(page.raw(), &mut size))?;
        let much = (wide as f32 / size.wide).min(tall as f32 / size.tall);
        let side = |n: f32| (n * much).round().max(1.0) as u32;

        let options = with_class("Windows.Data.Pdf.PdfPageRenderOptions", |name| {
            Object::from(|out| RoActivateInstance(name, out))
        })?
        .query(&OPTIONS)?;
        let (set_wide, set_tall): (SetSide, SetSide) = (options.method(9), options.method(11));
        let set_format: SetFormat = options.method(17);
        check(set_wide(options.raw(), side(size.wide)))?;
        check(set_tall(options.raw(), side(size.tall)))?;
        check(set_format(options.raw(), BMP))?;

        let memory = Object::from(|out| {
            *out = SHCreateMemStream(std::ptr::null(), 0);
            0
        })?;
        let sink = random(&memory)?;
        let render: Render = page.method(7);
        let task = Object::from(|out| render(page.raw(), sink.raw(), options.raw(), out))?;
        wait(&task)?;
        let mut out = [at, count].map(u32::to_le_bytes).concat();
        read_all(&memory, &mut out)?;
        Ok(out)
    }
}

/// Copia para o fim de `out` tudo o que foi escrito num IStream.
fn read_all(stream: &Object, out: &mut Vec<u8>) -> io::Result<()> {
    type Read = unsafe extern "system" fn(This, *mut c_void, u32, *mut u32) -> HRESULT;
    type Seek = unsafe extern "system" fn(This, i64, u32, *mut u64) -> HRESULT;
    let mut end = 0;
    // SAFETY: Read é 3 e Seek é 5 em IStream, e o buffer tem o tamanho informado.
    unsafe {
        let (read, seek): (Read, Seek) = (stream.method(3), stream.method(5));
        check(seek(stream.raw(), 0, 2, &mut end))?;
        check(seek(stream.raw(), 0, 0, std::ptr::null_mut()))?;
        let (start, mut got) = (out.len(), 0);
        out.resize(start + end as usize, 0);
        let to = out[start..].as_mut_ptr().cast();
        check(read(stream.raw(), to, end as u32, &mut got))?;
        out.truncate(start + got as usize);
        Ok(())
    }
}

/// A imagem de um arquivo BMP sem compactação.
fn picture(file: &[u8]) -> Option<Picture> {
    let number = |at: usize| Some(i32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let (start, wide, tall) = (number(10)?, number(18)?, number(22)?);
    let bits = number(28)? >> 16 & 0xFFFF;
    let bits = if bits == 0 { number(26)? >> 16 } else { bits };
    if wide <= 0 || tall == 0 || !matches!(bits, 24 | 32) {
        return None;
    }
    let row = (wide as usize * bits as usize).div_ceil(32) * 4;
    let points = file
        .get(start as usize..)?
        .get(..row * tall.unsigned_abs() as usize)?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            biHeight: tall,
            biPlanes: 1,
            biBitCount: bits as u16,
            ..Default::default()
        },
        ..Default::default()
    };
    let (mut room, none) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: a imagem criada tem o mesmo tamanho e o mesmo formato dos pontos copiados.
    let bitmap = unsafe {
        let bitmap = CreateDIBSection(none, &info, DIB_RGB_COLORS, &mut room, none, 0);
        if bitmap.is_null() || room.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(points.as_ptr(), room.cast(), points.len());
        bitmap
    };
    Picture::of(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::pipe::wide;

    /// Uma página deitada, toda azul, e outra em pé, toda vermelha.
    const SAMPLE: &[u8] = include_bytes!("../../../tests/duas-paginas.pdf");

    #[test]
    fn pagina_sai_na_proporcao_e_passar_do_fim_da_a_ultima() {
        let path = std::env::temp_dir().join(format!("snout-página-{}.pdf", std::process::id()));
        std::fs::write(&path, SAMPLE).unwrap();
        let name = wide(path.to_str().unwrap());
        // As outras threads dos testes usam o COM de outro jeito, e ele vale por thread.
        let pages = std::thread::spawn(move || {
            // SAFETY: a chamada só prepara esta thread.
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
            [0, 1, 9].map(|at| {
                let page = read(&draw(&name, at, 120, 120).unwrap()).unwrap();
                let size = (page.picture.wide, page.picture.tall);
                (page.at, page.count, size, page.picture.middle())
            })
        });
        let pages = pages.join().unwrap();
        // O arquivo já foi solto: dá para apagar.
        std::fs::remove_file(&path).unwrap();
        let (blue, red) = (0x00FF_0000, 0x0000_00FF);
        assert_eq!(pages[0], (0, 2, (120, 60), blue));
        assert_eq!(pages[1], (1, 2, (60, 120), red));
        assert_eq!(pages[2], pages[1]);
    }

    #[test]
    fn resposta_estranha_nao_vira_imagem() {
        for answer in [&[][..], &[1; 7], &[0; 60], &[0xFF; 200]] {
            assert!(read(answer).is_none(), "{} bytes", answer.len());
        }
        // Um BMP que diz ser maior do que é.
        let mut short = vec![0; 8 + 54 + 16];
        for (at, n) in [(10, 54), (14, 40), (18, 2), (22, 2), (26, 32 << 16 | 1)] {
            short[8 + at..][..4].copy_from_slice(&i32::to_le_bytes(n));
        }
        assert!(read(&short).is_some());
        short[8 + 18] = 3;
        assert!(read(&short).is_none());
    }
}
