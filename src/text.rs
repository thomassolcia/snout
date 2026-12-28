//! Os textos que a pessoa vê, em português quando o Windows está em português e em inglês nos demais.

use std::sync::OnceLock;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

pub struct Text {
    pub hint: &'static str,
    pub columns: [&'static str; 4],
    pub open: &'static str,
    pub reveal: &'static str,
    pub copy: &'static str,
    pub copy_path: &'static str,
    pub offline: &'static str,
    pub busy: &'static str,
    pub nothing: &'static str,
    pub item: &'static str,
    pub items: &'static str,

    pub setup: &'static str,
    pub tagline: &'static str,
    pub plan: &'static str,
    pub update_setup: &'static str,
    pub update_plan: &'static str,
    pub install: &'static str,
    pub update: &'static str,
    pub cancel: &'static str,
    pub installing: &'static str,
    pub updating: &'static str,
    pub ready: &'static str,
    pub ready_body: &'static str,
    pub updated_body: &'static str,
    pub launch: &'static str,
    pub close: &'static str,
    pub failed: &'static str,
    pub unknown: &'static str,
    pub retry: &'static str,
    pub uninstall: &'static str,
    pub uninstall_body: &'static str,
    pub remove: &'static str,
    pub removing: &'static str,
    pub removed: &'static str,
    pub removed_body: &'static str,

    /// Nome e descrição do serviço na lista de serviços do Windows.
    pub service: &'static str,
    pub service_body: &'static str,
}

static PORTUGUESE: Text = Text {
    hint: "Buscar arquivos e pastas",
    columns: ["Nome", "Pasta", "Tamanho", "Modificado"],
    open: "Abrir",
    reveal: "Mostrar na pasta",
    copy: "Copiar",
    copy_path: "Copiar caminho",
    offline: "O serviço do Snout não está rodando.",
    busy: "Lendo os discos…",
    nothing: "Nada encontrado.",
    item: "item",
    items: "itens",

    setup: "Instalar o Snout",
    tagline: "Encontra qualquer arquivo enquanto você digita.",
    plan: "O Snout fica em Arquivos de Programas, com um atalho no menu Iniciar e um serviço que liga junto com o Windows. Dá para remover em Configurações, na lista de aplicativos.",
    update_setup: "Atualizar o Snout",
    update_plan: "O Snout já está instalado. Esta versão entra no lugar da atual, e o índice é aproveitado.",
    install: "Instalar",
    update: "Atualizar",
    cancel: "Cancelar",
    installing: "Instalando…",
    updating: "Atualizando…",
    ready: "Pronto",
    ready_body: "O Snout está instalado. Na primeira vez ele leva alguns segundos para ler os discos.",
    updated_body: "O Snout está na versão nova.",
    launch: "Abrir o Snout",
    close: "Fechar",
    failed: "Não deu certo",
    unknown: "Uma das etapas falhou, e o Windows não disse por quê.",
    retry: "Tentar de novo",
    uninstall: "Remover o Snout?",
    uninstall_body: "O programa, o serviço e o índice são apagados. Os seus arquivos continuam como estão.",
    remove: "Remover",
    removing: "Removendo…",
    removed: "Snout removido",
    removed_body: "O programa, o serviço e o índice foram apagados deste computador.",

    service: "Snout (busca de arquivos)",
    service_body: "Mantém o índice dos arquivos em dia e responde às buscas da janela do Snout.",
};

static ENGLISH: Text = Text {
    hint: "Search files and folders",
    columns: ["Name", "Folder", "Size", "Modified"],
    open: "Open",
    reveal: "Show in folder",
    copy: "Copy",
    copy_path: "Copy path",
    offline: "The Snout service is not running.",
    busy: "Reading your disks…",
    nothing: "Nothing found.",
    item: "item",
    items: "items",

    setup: "Install Snout",
    tagline: "Finds any file as you type.",
    plan: "Snout goes into Program Files, with a Start menu shortcut and a service that starts with Windows. You can remove it in Settings, from the list of apps.",
    update_setup: "Update Snout",
    update_plan: "Snout is already installed. This version replaces it and keeps the index.",
    install: "Install",
    update: "Update",
    cancel: "Cancel",
    installing: "Installing…",
    updating: "Updating…",
    ready: "All set",
    ready_body: "Snout is installed. The first time, it takes a few seconds to read your disks.",
    updated_body: "Snout is up to date.",
    launch: "Open Snout",
    close: "Close",
    failed: "That didn't work",
    unknown: "One of the steps failed, and Windows didn't say why.",
    retry: "Try again",
    uninstall: "Remove Snout?",
    uninstall_body: "The program, its service and the index are deleted. Your files stay as they are.",
    remove: "Remove",
    removing: "Removing…",
    removed: "Snout removed",
    removed_body: "The program, its service and the index were deleted from this computer.",

    service: "Snout (file search)",
    service_body: "Keeps the file index up to date and answers searches from the Snout window.",
};

fn pick(language: u16) -> &'static Text {
    /// Os dez primeiros bits são o idioma. O resto diz de que país.
    const PORTUGUESE_ID: u16 = 0x16;
    if language & 0x3FF == PORTUGUESE_ID {
        &PORTUGUESE
    } else {
        &ENGLISH
    }
}

/// Os textos no idioma em que o Windows aparece para esta pessoa.
pub fn text() -> &'static Text {
    static CHOSEN: OnceLock<&'static Text> = OnceLock::new();
    // Para ver o outro idioma sem mexer no Windows. Não existe na versão final.
    #[cfg(debug_assertions)]
    if std::env::var("SNOUT_IDIOMA").is_ok_and(|v| v == "ingles") {
        return &ENGLISH;
    }
    // SAFETY: a chamada não recebe nada.
    CHOSEN.get_or_init(|| pick(unsafe { GetUserDefaultUILanguage() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portugues_de_qualquer_pais_e_ingles_para_o_resto() {
        for (language, open) in [
            (0x0416, "Abrir"),
            (0x0816, "Abrir"),
            (0x0409, "Open"),
            (0x0C0A, "Open"),
        ] {
            assert_eq!(pick(language).open, open, "{language:#06x}");
        }
    }
}
