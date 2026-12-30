//! Quanta memória o programa ocupa e como devolver a que sobrou.

#[cfg(windows)]
use windows_sys::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
#[cfg(windows)]
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Devolve ao Linux o que já foi liberado. Sem este pedido a biblioteca do C guarda o espaço para usar de novo.
#[cfg(unix)]
pub fn give_back() {
    // Só a glibc tem esta função. Com a musl o espaço grande já volta sozinho.
    #[cfg(target_env = "gnu")]
    // SAFETY: a chamada só mexe no que já foi liberado.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Faz todas as threads tirarem memória do mesmo lugar. A glibc dá um pedaço a cada uma, e o que sobra nesses pedaços [`give_back`] não alcança: com um milhão de arquivos, o serviço parado ocupava 7 MB em vez de 1,4. Precisa vir antes da primeira thread.
#[cfg(unix)]
pub fn share_one_heap() {
    #[cfg(target_env = "gnu")]
    // SAFETY: a chamada só leva dois números. Se não der, tudo continua como estava.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
    }
}

/// Os números deste processo, em bytes, como o Linux os conta.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// A que só ele ocupa.
    pub private: u64,
    /// A que está na memória agora, com a parte do índice que foi lida.
    pub resident: u64,
}

#[cfg(unix)]
pub fn usage() -> Usage {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let read = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        let number = line.and_then(|line| line.trim_end_matches("kB").trim().parse::<u64>().ok());
        number.unwrap_or_default() * 1024
    };
    Usage {
        private: read("Private_Clean:") + read("Private_Dirty:"),
        resident: read("Rss:"),
    }
}

/// Devolve ao Windows o que já foi liberado. Sem este pedido ele deixa o espaço reservado para o programa, na aposta de que vai ser usado de novo logo.
#[cfg(windows)]
pub fn give_back() {
    // A versão da estrutura e as opções, que ainda não existem.
    let how: [u32; 2] = [1, 0];
    // SAFETY: a estrutura tem o tamanho informado, e o endereço nulo quer dizer toda a memória do programa. Se não der, tudo continua como estava.
    unsafe {
        HeapSetInformation(
            std::ptr::null_mut(),
            HeapOptimizeResources,
            (&raw const how).cast(),
            size_of_val(&how),
        );
    }
}

/// Os números deste processo: `PrivateUsage` é a memória que só ele ocupa.
#[cfg(windows)]
pub fn usage() -> PROCESS_MEMORY_COUNTERS_EX {
    let mut info = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: a estrutura tem o tamanho informado e só é preenchida. A primeira parte dela é a estrutura comum.
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut info).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&info) as u32,
        );
    }
    info
}
