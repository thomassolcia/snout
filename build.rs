//! Embute nos programas o manifesto, o ícone e a ficha que o Windows mostra em Propriedades e no Gerenciador de Tarefas.
//!
//! O arquivo .res é montado aqui mesmo. O formato é simples, e assim o projeto não depende de achar o compilador de recursos da Microsoft.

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
    let icon = std::fs::read("assets/snout.ico").expect("falta assets/snout.ico");
    for (program, title, has_window) in [
        ("snout", "Snout", true),
        ("snout-service", "Snout search service", false),
        ("snout-cli", "Snout command line", false),
        ("snout-setup", "Snout Setup", true),
    ] {
        let path = Path::new(&out).join(format!("{program}.res"));
        std::fs::write(&path, resources(&icon, program, title)).unwrap();
        println!("cargo::rustc-link-arg-bin={program}={}", path.display());
        // Bibliotecas só da pasta do sistema. Sem isso, uma DLL plantada na pasta de downloads entraria no instalador e ganharia administrador junto com ele.
        println!("cargo::rustc-link-arg-bin={program}=/DEPENDENTLOADFLAG:0x800");
        if program == "snout" {
            println!("cargo::rustc-link-arg-bin={program}=delayimp.lib");
            for library in LATE {
                println!("cargo::rustc-link-arg-bin={program}=/DELAYLOAD:{library}");
            }
        }
        if has_window {
            // O manifesto pede os controles com o visual atual do Windows e a nitidez certa em cada monitor.
            println!("cargo::rustc-link-arg-bin={program}=/MANIFEST:EMBED");
            println!("cargo::rustc-link-arg-bin={program}=/MANIFESTINPUT:{folder}\\snout.manifest");
        }
    }
}

/// As bibliotecas que só alguns recursos da janela usam: as somas e a senha, a leitura dos documentos e a rede. Elas entram na memória no primeiro uso, que quase sempre é num processo à parte.
///
/// O aviso de só procurar na pasta do sistema não vale para estas. Na janela isso não abre brecha, porque ela roda de uma pasta em que só o administrador escreve. No instalador abriria, e por isso ele fica de fora.
const LATE: [&str; 3] = ["bcrypt.dll", "query.dll", "ws2_32.dll"];

/// Traz os programas já compilados para dentro do instalador.
fn pack(out: &Path) {
    // Os programas ficam na pasta que contém a "build" onde está OUT_DIR. Quantos níveis há entre as duas muda com a versão do Cargo.
    let build = out.ancestors().find(|p| p.ends_with("build")).unwrap();
    let profile = build.parent().unwrap();
    for name in ["snout.exe", "snout-service.exe", "snout-cli.exe"] {
        let from = profile.join(name);
        println!("cargo::rerun-if-changed={}", from.display());
        let bytes = std::fs::read(&from).unwrap_or_else(|_| {
            // Na versão de desenvolvimento um instalador vazio basta para conferir o código e ver a janela.
            assert!(
                std::env::var("PROFILE").unwrap() == "debug",
                "compile os programas antes do instalador, ou use o empacotar.ps1"
            );
            println!(
                "cargo::warning=instalador sem {name}: serve para ver a janela, e não para instalar"
            );
            Vec::new()
        });
        std::fs::write(out.join(name), bytes).unwrap();
    }
}

fn resources(icon: &[u8], program: &str, title: &str) -> Vec<u8> {
    let mut out = Vec::new();
    // Todo arquivo .res começa por um recurso vazio.
    push(&mut out, 0, 0, &[]);
    let word = |at: usize| u16::from_le_bytes([icon[at], icon[at + 1]]);
    let long = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
    // Num .ico cada tamanho aponta para um lugar do arquivo. No programa, para o número de um recurso.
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
    // O 0xFFFF avisa que tipo e nome são números, e não texto.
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

/// Um nó da árvore da ficha: tamanho total, tamanho do valor, se é texto, nome, valor e filhos.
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
        0xFEEF_04BD, // assinatura
        0x0001_0000, // versão desta estrutura
        high,
        low,
        high,
        low,
        0x3F,        // quais avisos abaixo valem
        0,           // nenhum aviso
        0x0004_0004, // Windows
        1,           // programa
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
    // Inglês dos Estados Unidos, em Unicode.
    let table = node("040904B0", &[], true, &texts);
    let strings = node("StringFileInfo", &[], true, &[table]);
    let languages = node("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[]);
    let vars = node("VarFileInfo", &[], true, &[languages]);
    node("VS_VERSION_INFO", &fixed, false, &[strings, vars])
}
