//! Embeds in the programs the manifest, the icon and the version info that Windows shows in Properties and in Task Manager.
//!
//! The .res file is built right here. The format is simple, so the project does not depend on finding Microsoft's resource compiler.

use std::path::Path;

const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;

fn main() {
    println!("cargo::rerun-if-changed=snout.manifest");
    println!("cargo::rerun-if-changed=assets/snout.ico");
    if !std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        return;
    }
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let out = std::env::var("OUT_DIR").unwrap();
    if std::env::var_os("CARGO_FEATURE_SETUP").is_some() {
        pack(Path::new(&out));
    }
    let icon = std::fs::read("assets/snout.ico").expect("assets/snout.ico is missing");
    for (program, title, has_window) in [
        ("snout", "Snout", true),
        ("snout-service", "Snout search service", false),
        ("snout-cli", "Snout command line", false),
        ("snout-setup", "Snout Setup", true),
    ] {
        let path = Path::new(&out).join(format!("{program}.res"));
        std::fs::write(&path, resources(&icon, program, title)).unwrap();
        println!("cargo::rustc-link-arg-bin={program}={}", path.display());
        // Libraries only from the system folder. Without this, a DLL planted in the downloads folder would be loaded into the installer and get administrator rights along with it.
        println!("cargo::rustc-link-arg-bin={program}=/DEPENDENTLOADFLAG:0x800");
        if program == "snout" {
            println!("cargo::rustc-link-arg-bin={program}=delayimp.lib");
            for library in LATE {
                println!("cargo::rustc-link-arg-bin={program}=/DELAYLOAD:{library}");
            }
        }
        if has_window {
            // The manifest asks for controls with the current Windows look and for the right sharpness on each monitor.
            println!("cargo::rustc-link-arg-bin={program}=/MANIFEST:EMBED");
            println!("cargo::rustc-link-arg-bin={program}=/MANIFESTINPUT:{folder}\\snout.manifest");
        }
    }
}

/// The libraries that only some features of the window use: the hashes and the password, reading documents, the network and looking for a new version. They are loaded into memory on first use, which is almost always in a separate process.
///
/// The rule of searching only the system folder does not apply to these. In the window this opens no hole, because it runs from a folder only the administrator can write to. In the installer it would, so the installer is left out.
const LATE: [&str; 5] = [
    "bcrypt.dll",
    "iphlpapi.dll",
    "query.dll",
    "winhttp.dll",
    "ws2_32.dll",
];

/// Brings the already compiled programs into the installer.
fn pack(out: &Path) {
    // The programs are in the folder that contains the "build" one where OUT_DIR is. How many levels there are between the two changes with the Cargo version.
    let build = out.ancestors().find(|p| p.ends_with("build")).unwrap();
    let profile = build.parent().unwrap();
    for name in ["snout.exe", "snout-service.exe", "snout-cli.exe"] {
        let from = profile.join(name);
        println!("cargo::rerun-if-changed={}", from.display());
        let bytes = std::fs::read(&from).unwrap_or_else(|_| {
            // In a development build an empty installer is enough to check the code and see the window.
            assert!(
                std::env::var("PROFILE").unwrap() == "debug",
                "build the programs before the installer, or use package.ps1"
            );
            println!(
                "cargo::warning=installer without {name}: good for looking at the window, not for installing"
            );
            Vec::new()
        });
        std::fs::write(out.join(name), bytes).unwrap();
    }
}

fn resources(icon: &[u8], program: &str, title: &str) -> Vec<u8> {
    let mut out = Vec::new();
    // Every .res file starts with an empty resource.
    push(&mut out, 0, 0, &[]);
    let word = |at: usize| u16::from_le_bytes([icon[at], icon[at + 1]]);
    let long = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
    // In an .ico each size points to a place in the file. In the program, to the number of a resource.
    let mut group = icon[..6].to_vec();
    for i in 0..word(4) {
        let entry = 6 + 16 * i as usize;
        let (len, start) = (long(entry + 8), long(entry + 12));
        push(&mut out, ICON, i + 1, &icon[start..start + len]);
        group.extend(&icon[entry..entry + 12]);
        group.extend((i + 1).to_le_bytes());
    }
    push(&mut out, ICON_GROUP, 1, &group);
    push(&mut out, VERSION, 1, &version(program, title));
    out
}

fn push(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    const HEADER: u32 = 32;
    const LANGUAGE: u16 = 0x0409;
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(HEADER.to_le_bytes());
    // The 0xFFFF says that type and name are numbers, not text.
    for n in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(n.to_le_bytes());
    }
    out.extend([0; 4]);
    out.extend([0; 2]);
    out.extend(if kind == 0 { 0 } else { LANGUAGE }.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    align(out);
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

/// A node of the version info tree: total size, value size, whether it is text, name, value and children.
fn node(key: &str, value: &[u8], is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let count = if is_text {
        value.len() / 2
    } else {
        value.len()
    };
    let mut out = vec![0, 0];
    out.extend((count as u16).to_le_bytes());
    out.extend((is_text as u16).to_le_bytes());
    out.extend(wide(key));
    align(&mut out);
    out.extend(value);
    for child in children {
        align(&mut out);
        out.extend(child);
    }
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn version(program: &str, title: &str) -> Vec<u8> {
    let part = |name: &str| -> u32 {
        let text = std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
        text.parse().unwrap()
    };
    let high = part("MAJOR") << 16 | part("MINOR");
    let low = part("PATCH") << 16;
    let full = std::env::var("CARGO_PKG_VERSION").unwrap();
    let fixed: Vec<u8> = [
        0xFEEF_04BD, // signature
        0x0001_0000, // version of this structure
        high,
        low,
        high,
        low,
        0x3F,        // which flags below are valid
        0,           // no flags
        0x0004_0004, // Windows
        1,           // program
        0,
        0,
        0,
    ]
    .iter()
    .flat_map(|n: &u32| n.to_le_bytes())
    .collect();
    let file = format!("{program}.exe");
    let texts: Vec<Vec<u8>> = [
        ("CompanyName", "Thomas Solcia"),
        ("FileDescription", title),
        ("FileVersion", &full),
        ("InternalName", program),
        ("OriginalFilename", &file),
        ("ProductName", "Snout"),
        ("ProductVersion", &full),
    ]
    .iter()
    .map(|(key, value)| node(key, &wide(value), true, &[]))
    .collect();
    // US English, in Unicode.
    let table = node("040904B0", &[], true, &texts);
    let strings = node("StringFileInfo", &[], true, &[table]);
    let languages = node("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[]);
    let vars = node("VarFileInfo", &[], true, &[languages]);
    node("VS_VERSION_INFO", &fixed, false, &[strings, vars])
}
