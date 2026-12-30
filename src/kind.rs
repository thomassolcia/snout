//! The type of each item, taken only from the extension of the name.
//!
//! Looking inside the file would be more accurate, but would require opening hundreds of thousands of them. The extension is already in memory.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Folder,
    Document,
    Picture,
    Video,
    Audio,
    Archive,
    Program,
    Code,
    Other,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Folder,
        Self::Document,
        Self::Picture,
        Self::Video,
        Self::Audio,
        Self::Archive,
        Self::Program,
        Self::Code,
        Self::Other,
    ];

    /// `extension` in lowercase and without the dot, as it comes out of [`extension`] with a name already in comparable form.
    pub fn of(is_dir: bool, extension: &[u8]) -> Self {
        if is_dir {
            return Self::Folder;
        }
        match extension {
            b"pdf" | b"txt" | b"md" | b"rtf" | b"doc" | b"docx" | b"docm" | b"dot" | b"dotx"
            | b"dotm" | b"odt" | b"ott" | b"xls" | b"xlsx" | b"xlsm" | b"xlsb" | b"xlt"
            | b"xltx" | b"xltm" | b"ods" | b"csv" | b"tsv" | b"ppt" | b"pptx" | b"pptm"
            | b"pps" | b"ppsx" | b"ppsm" | b"pot" | b"potx" | b"potm" | b"odp" | b"odg"
            | b"pub" | b"vsd" | b"vsdx" | b"one" | b"wps" | b"wpd" | b"xps" | b"oxps" | b"epub"
            | b"mobi" | b"azw3" | b"djvu" | b"tex" | b"pages" | b"numbers" | b"key" | b"eml"
            | b"msg" | b"ics" | b"vcf" => Self::Document,
            b"jpg" | b"jpeg" | b"jpe" | b"jfif" | b"png" | b"apng" | b"gif" | b"bmp" | b"dib"
            | b"webp" | b"avif" | b"heic" | b"heif" | b"jxl" | b"jxr" | b"tif" | b"tiff"
            | b"ico" | b"cur" | b"ani" | b"svg" | b"svgz" | b"psd" | b"psb" | b"ai" | b"eps"
            | b"xcf" | b"kra" | b"tga" | b"dds" | b"hdr" | b"exr" | b"wmf" | b"emf" | b"pcx"
            | b"raw" | b"dng" | b"cr2" | b"cr3" | b"nef" | b"arw" | b"orf" | b"rw2" => {
                Self::Picture
            }
            b"mp4" | b"m4v" | b"mkv" | b"webm" | b"avi" | b"mov" | b"qt" | b"wmv" | b"asf"
            | b"flv" | b"f4v" | b"mpg" | b"mpeg" | b"mpe" | b"m1v" | b"m2v" | b"mp2v" | b"m2ts"
            | b"mts" | b"vob" | b"ogv" | b"ogm" | b"3gp" | b"3g2" | b"rm" | b"rmvb" | b"divx"
            | b"swf" => Self::Video,
            b"mp3" | b"m4a" | b"m4b" | b"aac" | b"flac" | b"wav" | b"wave" | b"wma" | b"ogg"
            | b"oga" | b"opus" | b"aif" | b"aiff" | b"aifc" | b"ape" | b"alac" | b"ac3"
            | b"dts" | b"amr" | b"mka" | b"mid" | b"midi" | b"mp2" | b"mpc" | b"weba" | b"wv"
            | b"m3u" | b"m3u8" | b"pls" => Self::Audio,
            b"zip" | b"rar" | b"7z" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"tbz2" | b"xz"
            | b"txz" | b"zst" | b"lz" | b"lz4" | b"lzma" | b"br" | b"z" | b"cab" | b"arj"
            | b"ace" | b"lzh" | b"iso" | b"img" | b"wim" | b"jar" => Self::Archive,
            b"exe" | b"msi" | b"msix" | b"msixbundle" | b"appx" | b"appxbundle" | b"msp"
            | b"msu" | b"com" | b"scr" | b"bat" | b"cmd" | b"ps1" | b"vbs" | b"lnk" | b"apk" => {
                Self::Program
            }
            b"rs" | b"c" | b"h" | b"cc" | b"cpp" | b"cxx" | b"hpp" | b"hxx" | b"cs" | b"java"
            | b"kt" | b"kts" | b"swift" | b"go" | b"py" | b"pyw" | b"ipynb" | b"rb" | b"php"
            | b"pl" | b"lua" | b"r" | b"dart" | b"scala" | b"js" | b"mjs" | b"cjs" | b"jsx"
            | b"ts" | b"tsx" | b"vue" | b"svelte" | b"astro" | b"html" | b"htm" | b"css"
            | b"scss" | b"sass" | b"less" | b"json" | b"jsonc" | b"json5" | b"xml" | b"xsl"
            | b"yaml" | b"yml" | b"toml" | b"ini" | b"sql" | b"sh" | b"psm1" | b"psd1" | b"asm"
            | b"vb" | b"pas" | b"gradle" | b"cmake" | b"proto" | b"graphql" | b"sol" => Self::Code,
            _ => Self::Other,
        }
    }
}

/// What comes after the last dot. A piece with a space is the rest of a sentence, as in `v1.2 final`, and not an extension.
pub fn extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|b| matches!(b, b'.' | b' ')) {
        Some(at) if name[at] == b'.' => &name[at + 1..],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold::folded;

    fn kind(name: &str) -> Kind {
        Kind::of(false, extension(&folded(name.as_bytes())))
    }

    #[test]
    fn extension_is_what_comes_after_the_last_dot() {
        for (name, found) in [
            ("foto.jpg", "jpg"),
            ("pacote.tar.gz", "gz"),
            (".gitignore", "gitignore"),
            ("sem extensão", ""),
            ("termina em ponto.", ""),
            ("Relatório v1.2 final", ""),
            ("", ""),
        ] {
            assert_eq!(extension(name.as_bytes()), found.as_bytes(), "{name}");
        }
    }

    #[test]
    fn type_ignores_case_and_folder_comes_before_the_name() {
        assert_eq!(kind("Relatório.PDF"), Kind::Document);
        assert_eq!(kind("praia.JPeG"), Kind::Picture);
        assert_eq!(kind("aula.mkv"), Kind::Video);
        assert_eq!(kind("demo.mp3"), Kind::Audio);
        assert_eq!(kind("backup.7z"), Kind::Archive);
        assert_eq!(kind("setup.exe"), Kind::Program);
        assert_eq!(kind("main.rs"), Kind::Code);
        assert_eq!(kind("kernel32.dll"), Kind::Other);
        assert_eq!(kind("LEIAME"), Kind::Other);
        // A folder called "fotos.zip" is still a folder.
        assert_eq!(Kind::of(true, b"zip"), Kind::Folder);
    }

    #[test]
    fn type_list_is_in_the_order_of_the_enum() {
        assert!(Kind::ALL.is_sorted());
        assert_eq!(Kind::ALL.map(|k| k as usize), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }
}
