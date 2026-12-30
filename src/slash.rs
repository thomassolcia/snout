//! The slash that separates folders in a path, which changes from one system to another.
//!
//! Compiling on Windows with `--cfg snout_unix` puts the Linux slash in the whole engine. It is only for the tests: what in it doesn't depend on the system can be checked both ways on the same machine.

/// On Linux everything starts at a single root, which has no name, and `:` is a letter like any other.
pub const IS_UNIX: bool = cfg!(any(unix, snout_unix));
pub const SLASH: char = if IS_UNIX { '/' } else { '\\' };
pub const BYTE: u8 = SLASH as u8;
/// What only exists in a path, and never in a name.
pub const SIGNS: &[char] = if IS_UNIX { &['/'] } else { &[':', '\\'] };
/// How a server's path starts. On Linux it doesn't exist: a network folder sits inside any other.
const FAR: &str = r"\\";

/// How many characters at the start of the path are the slashes of a server.
pub fn far(path: &[u8]) -> usize {
    if !IS_UNIX && path.starts_with(FAR.as_bytes()) {
        FAR.len()
    } else {
        0
    }
}

/// Whether whoever wrote this started from the root, and not from just any folder: a server on Windows, the first slash on Linux.
pub fn is_rooted(text: &str) -> bool {
    text.starts_with(if IS_UNIX { "/" } else { FAR })
}

/// Whether this is a Linux folder written whole, such as `/home/ana/`. On Windows the drive letter already says where the path starts.
pub fn is_whole_folder(text: &str) -> bool {
    IS_UNIX && text.len() > 1 && text.starts_with(SLASH) && text.ends_with(SLASH)
}

/// The tests write the paths and the searches as on Windows. From here they come out with the system's slash, and come back to be compared.
#[cfg(test)]
pub(crate) mod test {
    use super::*;

    pub fn way(path: &str) -> String {
        path.replace('\\', SLASH.encode_utf8(&mut [0; 4]))
    }

    pub fn ways(paths: &[impl AsRef<str>]) -> Vec<String> {
        paths.iter().map(|path| way(path.as_ref())).collect()
    }

    pub fn back(path: Vec<u8>) -> String {
        String::from_utf8(path).unwrap().replace(SLASH, "\\")
    }

    /// A search written for Windows that asks for the same thing on Linux, where `c:` is a name like any other and the leading slash is the root.
    pub fn ask(text: &str) -> String {
        if !IS_UNIX {
            return text.to_owned();
        }
        // In an expression the `|` belongs to it, and not to the search.
        let words = text.split_inclusive(' ').flat_map(|word| {
            let has_regex = word.contains("regex:");
            word.split_inclusive(move |c| !has_regex && "|<>".contains(c))
        });
        words.map(word).collect()
    }

    fn word(word: &str) -> String {
        let (not, bare) = match word.strip_prefix('!') {
            Some(bare) => ("!", bare),
            None => ("", word),
        };
        let start = bare.trim_end_matches([' ', '|', '<', '>']);
        if let Some(at) = bare.find("regex:") {
            let bare = bare.replace(r"\\", "/");
            let has_disk = ["^c:", "^d:"].iter().any(|disk| bare[at..].contains(disk));
            if has_disk && !bare.contains('/') {
                return format!("{not}{}", bare.replacen("regex:", "path:regex:", 1));
            }
            return format!("{not}{bare}");
        }
        if ["c:", "d:", "C:", "D:"].contains(&start) {
            return format!("{not}path:{bare}");
        }
        let has_wildcard = start.contains(['*', '?']);
        // `\a\` is any folder with that name, and on Linux `/a/` is only the one at the root.
        if !has_wildcard && start.len() > 1 && start.starts_with('\\') && start.ends_with('\\') {
            let (folder, rest) = bare.split_at(start.len());
            return format!("{not}{}**{rest}", way(folder.trim_start_matches('\\')));
        }
        let bare = if has_wildcard {
            bare.trim_start_matches('\\')
        } else {
            bare
        };
        format!("{not}{}", way(bare))
    }

    #[test]
    fn path_round_trips() {
        assert_eq!(way(r"C:\a\b"), format!("C:{SLASH}a{SLASH}b"));
        assert_eq!(back(way(r"C:\a\b").into()), r"C:\a\b");
        let is_same = ask(r"\a\* !c: regex:\\a") == r"\a\* !c: regex:\\a";
        assert_eq!(is_same, !IS_UNIX);
        let wanted = if IS_UNIX { "a/**|b/" } else { r"\a\|b\" };
        assert_eq!(ask(r"\a\|b\"), wanted);
    }
}
