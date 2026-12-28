//! Quanta memória o programa ocupa e como devolver a que sobrou.

use windows_sys::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Devolve ao Windows o que já foi liberado. Sem este pedido ele deixa o espaço reservado para o programa, na aposta de que vai ser usado de novo logo.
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
