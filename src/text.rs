//! Os textos que a pessoa vê, em português quando o Windows está em português e em inglês nos demais.

use crate::slash::IS_UNIX;
use std::sync::OnceLock;
#[cfg(windows)]
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

/// Nos menus, o `&` vem antes da letra que escolhe a linha pelo teclado. O `*` guarda o lugar de um pedaço que muda, e o `#` o de um segundo.
pub struct Text {
    pub hint: &'static str,
    pub offline: &'static str,
    pub busy: &'static str,
    pub nothing: &'static str,
    /// Nada na busca, sem termo nem filtro que explique.
    pub nothing_there: &'static str,
    pub nothing_in: &'static str,
    /// Um termo como `tamanho:` ou `data:` escrito de um jeito que o Snout não conhece.
    pub unclear: &'static str,
    /// Para quem tirou a tecla da ajuda.
    pub unclear_bare: &'static str,
    /// Um `|` com um termo que o índice sabe responder de um lado e um que precisa abrir os arquivos do outro.
    pub mixed: &'static str,
    /// Enquanto os arquivos são lidos, com quantos já foram e quantos são. Depois, quantos não deu para ler.
    pub looking: &'static str,
    pub unread: &'static str,
    pub unread_many: &'static str,
    pub look_failed: &'static str,
    pub no_reader: &'static str,
    pub nothing_read: &'static str,
    pub own_fields: [&'static str; 10],
    /// O que separa as casas de um número, e como cada uma das oito posições de uma foto é dita. No Windows os dois vêm dele.
    pub decimal: &'static str,
    pub turns: [&'static str; 8],
    pub more_columns: &'static str,
    pub more_title: &'static str,
    pub more_note: &'static str,
    pub more_keys: &'static str,
    pub more_find: &'static str,
    pub more_none: &'static str,
    pub more_full: &'static str,
    pub more_failed: &'static str,
    /// Como o leitor de tela diz uma coluna que já aparece.
    pub more_checked: &'static str,
    /// A tela que dá nome novo a vários itens.
    pub rename_title: &'static str,
    pub rename_name: &'static str,
    pub rename_insert: &'static str,
    pub rename_note: &'static str,
    pub rename_swap: &'static str,
    pub rename_with: &'static str,
    pub rename_regex: &'static str,
    pub rename_whole: &'static str,
    pub rename_go: &'static str,
    /// As partes do menu Inserir: o que cada uma é e como ela se escreve.
    pub rename_pieces: [(&'static str, &'static str); 12],
    /// `*` é o nome de agora e `#`, o novo.
    pub rename_spoken: &'static str,
    pub rename_none: &'static str,
    pub rename_one: &'static str,
    pub rename_count: &'static str,
    pub rename_piece: &'static str,
    pub rename_find: &'static str,
    /// `*` é o nome de agora e `#`, o que há de errado com o novo.
    pub rename_flaw: &'static str,
    pub flaw_empty: &'static str,
    pub flaw_letter: &'static str,
    pub flaw_control: &'static str,
    pub flaw_reserved: &'static str,
    pub flaw_long: &'static str,
    pub flaw_twice: &'static str,
    pub flaw_taken: &'static str,
    pub rename_most: &'static str,
    pub renamed_one: &'static str,
    pub renamed_many: &'static str,
    pub rename_failed: &'static str,
    pub rename_failed_body: &'static str,
    pub rename_taken_body: &'static str,
    pub rename_broken: &'static str,
    pub rename_broken_body: &'static str,
    /// O que o `snout-cli` escreve no terminal.
    pub cli_help: &'static str,
    pub cli_option: &'static str,
    pub cli_value: &'static str,
    pub cli_unclear: &'static str,
    pub cli_failed: &'static str,
    /// A língua, a lista e o que mais só um leitor de tela diz.
    pub locale: &'static str,
    pub results: &'static str,
    pub starred: &'static str,
    pub unstarred: &'static str,
    /// A lixeira e a troca de nome no Linux, onde quem faz as perguntas e explica o que falhou é o Snout.
    pub binned: [&'static str; 2],
    pub erased: [&'static str; 2],
    pub no_trash: &'static str,
    pub no_trash_body: &'static str,
    pub in_trash: &'static str,
    pub in_trash_body: &'static str,
    pub trash_many_body: &'static str,
    pub erase_one: &'static str,
    pub erase_many: &'static str,
    pub erase_body: &'static str,
    pub undeleted: [&'static str; 2],
    pub unrenamed: &'static str,
    pub name_taken: &'static str,
    pub denied: &'static str,
    pub read_only: &'static str,
    pub name_long: &'static str,
    pub name_wrong: &'static str,
    pub has_disk: &'static str,
    pub system_said: &'static str,
    /// O mesmo na janela, e o que mais só acontece no Linux.
    pub no_pages: &'static str,
    pub no_terminal: &'static str,
    pub unopened: &'static str,
    /// Copiar e mover no Linux, onde quem pergunta e conta o que houve também é o Snout. Dos pares, o primeiro é de copiar.
    pub carrying: [&'static str; 2],
    /// `*` é quanto já foi, e `#`, o tamanho de tudo.
    pub carrying_part: &'static str,
    pub stop_carrying: &'static str,
    pub carry_busy: &'static str,
    /// `*` é quantos itens, e `#`, o nome da pasta.
    pub copied: [&'static str; 2],
    pub moved: [&'static str; 2],
    pub halted: [&'static str; 2],
    pub uncarried: [&'static str; 2],
    pub uncarried_many: [&'static str; 2],
    pub unmoved_note: &'static str,
    pub clash_one: &'static str,
    pub clash_many: &'static str,
    pub clash_note: &'static str,
    pub clash_both: &'static str,
    pub clash_replace: &'static str,
    pub why_inside: &'static str,
    pub why_unread: &'static str,
    pub why_special: &'static str,
    pub why_no_trash: &'static str,
    pub why_full: &'static str,
    pub why_not_mine: &'static str,
    /// O que impede um nome no Linux, onde quase tudo vale, e por que os de vários não mudaram.
    pub flaw_sign: &'static str,
    pub flaw_dots: &'static str,
    pub flaw_big: &'static str,
    pub rename_failed_here: &'static str,
    pub rename_broken_here: &'static str,
    pub folder: &'static str,
    pub folder_wrong: &'static str,
    pub unlinked: &'static str,
    /// Abrir com um programa escolhido na hora.
    pub with_find: &'static str,
    pub with_none: &'static str,
    pub with_usual: &'static str,
    pub with_known: &'static str,
    pub no_desktop: &'static str,
    /// O nome de um atalho para a raiz, que não tem nome.
    pub root: &'static str,

    /// Arquivo, Editar, Exibir, Pesquisar, Favoritos e Ajuda.
    pub bar: [&'static str; 6],
    pub open: &'static str,
    pub open_with: &'static str,
    pub reveal: &'static str,
    pub cut: &'static str,
    pub copy: &'static str,
    pub copy_to: &'static str,
    pub move_to: &'static str,
    /// O título e o botão de quem pergunta a pasta. O `*` é quantos itens são.
    pub copy_into: &'static str,
    pub copy_here: &'static str,
    pub move_into: &'static str,
    pub move_here: &'static str,
    pub nothing_to_move: &'static str,
    pub nothing_to_move_body: &'static str,
    pub copy_name: &'static str,
    pub copy_path: &'static str,
    pub copy_more: &'static str,
    pub copy_folder: &'static str,
    pub copy_stem: &'static str,
    pub copy_table: &'static str,
    pub terminal: &'static str,
    /// O idioma das páginas, para o navegador e o leitor de tela.
    pub web_language: &'static str,
    pub web_line: &'static str,
    pub web_title: &'static str,
    /// O que há naquela tela, nas opções.
    pub web_about: &'static str,
    pub web_on: &'static str,
    pub web_open: &'static str,
    pub web_port: &'static str,
    pub web_password: &'static str,
    pub web_keep: &'static str,
    pub web_least: &'static str,
    pub web_need: &'static str,
    pub web_short: &'static str,
    pub web_long: &'static str,
    pub web_bad_port: &'static str,
    pub web_taken: &'static str,
    pub web_where: &'static str,
    pub web_is_off: &'static str,
    pub web_note: &'static str,
    pub web_net: &'static str,
    pub web_save: &'static str,
    pub web_go: &'static str,
    pub web_failed: &'static str,
    pub web_enter: &'static str,
    pub web_leave: &'static str,
    pub web_wrong: &'static str,
    pub web_wait: &'static str,
    pub web_locked: &'static str,
    pub web_search: &'static str,
    pub web_previous: &'static str,
    pub web_next: &'static str,
    pub web_content: &'static str,
    pub web_missing: &'static str,
    pub web_other: &'static str,
    pub web_refused: &'static str,
    pub web_odd: &'static str,
    pub web_broken: &'static str,
    pub dates_line: &'static str,
    pub dates_title: &'static str,
    pub dates_many: &'static str,
    /// Os campos, na ordem de `Dates`.
    pub dates_names: [&'static str; 3],
    pub dates_note: &'static str,
    pub dates_undo: &'static str,
    pub dates_wrong: &'static str,
    pub dates_go: &'static str,
    pub dated: &'static str,
    pub dated_many: &'static str,
    pub dates_failed: &'static str,
    pub dates_failed_one: &'static str,
    pub dates_failed_many: &'static str,
    pub link: &'static str,
    /// O que o rodapé diz quando um atalho, ou vários, ficam prontos.
    pub linked: &'static str,
    pub linked_many: &'static str,
    pub rename: &'static str,
    pub delete: &'static str,
    pub erase: &'static str,
    pub properties: &'static str,
    pub more: &'static str,
    pub gone: &'static str,
    pub too_many_here: &'static str,
    pub export: &'static str,
    /// O título de quem pergunta onde guardar, o nome sugerido e os dois tipos de arquivo.
    pub export_title: &'static str,
    pub export_name: &'static str,
    pub export_sheet: &'static str,
    pub export_paths: &'static str,
    /// O que o rodapé diz durante e depois.
    pub exporting: &'static str,
    /// O primeiro `*` é quantos já foram, e o segundo, quantos são.
    pub exporting_columns: &'static str,
    pub stop_export: &'static str,
    pub exported: &'static str,
    pub exported_many: &'static str,
    pub export_failed: &'static str,
    pub export_lost: &'static str,
    pub export_efu: &'static str,
    /// O botão que salva e, onde o sistema não pergunta o arquivo, o título do campo e o que há de errado nele.
    pub export_go: &'static str,
    pub export_file: &'static str,
    pub export_wrong: &'static str,
    pub export_over: &'static str,
    pub open_list: &'static str,
    pub open_list_title: &'static str,
    pub list_types: &'static str,
    pub list_failed: &'static str,
    pub list_wrong: &'static str,
    pub list_missing: &'static str,
    /// O que uma lista guardada diz no lugar do que se diz do computador: na dica do campo, enquanto é lida e no rodapé, com a data dela.
    pub list_hint: &'static str,
    pub list_busy: &'static str,
    pub list_of: &'static str,
    pub select_all: &'static str,
    pub undo: &'static str,
    pub paste: &'static str,
    /// Apaga o texto marcado num campo, e nunca um arquivo.
    pub clear: &'static str,
    pub invert: &'static str,
    pub exit: &'static str,
    pub filter_bar: &'static str,
    pub preview: &'static str,
    /// No painel: sem nada escolhido, o nome do campo de texto e o que se diz de cada arquivo. Na página, `*` é qual e `#` é o total.
    pub preview_empty: &'static str,
    pub preview_text: &'static str,
    pub preview_page: &'static str,
    pub preview_cut: &'static str,
    pub preview_blank: &'static str,
    pub preview_away: &'static str,
    pub preview_none: &'static str,
    pub on_top: &'static str,
    pub go_search: &'static str,
    pub help: &'static str,
    pub about: &'static str,
    pub filter: &'static str,
    pub show_columns: &'static str,
    pub show_as: &'static str,
    /// Detalhes e os três tamanhos de miniatura.
    pub looks: [&'static str; 4],
    pub sort: &'static str,
    /// Nome, pasta, tamanho, data, extensão, tipo, criação, acesso, atributos e a mudança que o Snout viu.
    pub orders: [&'static str; 10],
    pub ascending: &'static str,
    pub descending: &'static str,
    /// Nome, pasta, tipo, tamanho, data, criação, acesso, mudança e atributos.
    pub columns: [&'static str; 9],
    /// Tudo, e depois os tipos na ordem de `Kind`, menos o último.
    pub filters: [&'static str; 9],
    pub other_filters: &'static str,
    pub history: &'static str,
    pub no_history: &'static str,
    pub keep_history: &'static str,
    pub clear_history: &'static str,
    pub outside: &'static str,
    /// Liga a linha no Explorer, e como ela aparece lá.
    pub in_explorer: &'static str,
    pub in_terminal: &'static str,
    pub explorer_line: &'static str,
    pub keep_runs: &'static str,
    pub clear_runs: &'static str,
    pub add_favorite: &'static str,
    pub remove_favorite: &'static str,
    pub no_favorites: &'static str,
    pub full_favorites: &'static str,
    pub full_favorites_body: &'static str,
    pub organize: &'static str,
    pub organize_title: &'static str,
    pub organize_note: &'static str,
    pub organize_keys: &'static str,
    pub move_up: &'static str,
    pub move_down: &'static str,
    pub name_title: &'static str,
    pub name_note: &'static str,
    pub by_size: &'static str,
    pub by_date: &'static str,
    /// Os tamanhos e as datas prontos do menu: a linha e o que ela escreve no campo. O primeiro tira o que houver.
    pub sizes: [(&'static str, &'static str); 7],
    pub dates: [(&'static str, &'static str); 7],
    /// O submenu das outras datas e dos atributos, os quatro que há nele e o que cada um oferece.
    pub by_others: &'static str,
    pub others: [&'static str; 4],
    pub created: [(&'static str, &'static str); 7],
    pub accessed: [(&'static str, &'static str); 7],
    pub seen: [(&'static str, &'static str); 7],
    pub attributes: [(&'static str, &'static str); 7],
    pub repeated: (&'static str, &'static str),
    /// O submenu do que se liga para a busca inteira, na ordem de `Manner`, e como o rodapé lembra que está ligado.
    pub comparing: &'static str,
    pub comparing_title: &'static str,
    pub manners: [&'static str; 5],
    pub manners_on: [&'static str; 5],
    /// A lista do que mudou por último. Nela o `*` é a quantidade ou como era antes, e o `#` é a pasta de agora.
    pub latest: &'static str,
    pub latest_title: &'static str,
    pub latest_note: &'static str,
    pub latest_find: &'static str,
    pub latest_all: &'static str,
    pub latest_reading: &'static str,
    pub latest_none: &'static str,
    pub latest_one: &'static str,
    pub latest_many: &'static str,
    pub latest_most: &'static str,
    pub latest_keys: &'static str,
    pub latest_renamed: &'static str,
    pub latest_moved: &'static str,
    /// O mesmo no Linux, onde quem anota é o serviço.
    pub latest_note_here: &'static str,
    pub latest_all_here: &'static str,
    pub latest_reading_here: &'static str,
    pub latest_gone: &'static str,
    /// Na ordem de `Event`.
    pub latest_events: [&'static str; 6],
    /// A tela dos discos.
    pub drives: &'static str,
    /// O botão das opções que abre a tela.
    pub drives_open: &'static str,
    pub drives_title: &'static str,
    pub drives_about: &'static str,
    pub drives_notes: [&'static str; 2],
    pub drives_put: &'static str,
    pub drives_again: &'static str,
    pub drives_asking: &'static str,
    pub drives_left: &'static str,
    pub drives_back: &'static str,
    pub drives_reading: &'static str,
    /// Na ordem de `Standing`.
    pub drives_standing: [&'static str; 4],
    /// As da janela do Linux, em que um disco é uma pasta e quem pede a senha é o sistema.
    pub drives_root: &'static str,
    pub drives_note_here: &'static str,
    pub drives_asking_here: &'static str,
    pub drives_by_hand: &'static str,
    pub inside: (&'static str, &'static str),
    /// Os tipos na ordem de `Kind`, com o lugar da extensão.
    pub kinds: [&'static str; 9],

    pub options: &'static str,
    pub options_title: &'static str,
    pub key_title: &'static str,
    pub key_note: &'static str,
    pub key_none: &'static str,
    pub key_hint: &'static str,
    /// Aqui e abaixo o `*` é a combinação, e o `#` o que ela escreve.
    pub key_ready: &'static str,
    pub key_wrong: &'static str,
    pub key_few: &'static str,
    pub key_types: &'static str,
    pub key_taken: &'static str,
    /// A linha do menu que leva à tela da combinação.
    pub key_menu: &'static str,
    /// O ambiente ainda não respondeu. O `*` é a combinação, como nas outras.
    pub key_asking: &'static str,
    /// Quando é o ambiente que guarda a tecla.
    pub key_system: &'static str,
    /// Quando o ambiente aceita o pedido e deixa a tecla para as preferências dele.
    pub key_unset: &'static str,
    pub key_lost: &'static str,
    pub space_bar: &'static str,
    pub without_title: &'static str,
    /// No menu do Linux, onde não há uma tela de opções, e o título e o botão de quem pergunta a pasta.
    pub without_open: &'static str,
    pub without_pick: &'static str,
    pub without_go: &'static str,
    pub without_note: &'static str,
    pub without_none: &'static str,
    pub without_old: &'static str,
    pub without_full: &'static str,
    pub without_far: &'static str,
    pub network_title: &'static str,
    pub network_note: &'static str,
    pub network_none: &'static str,
    pub network_new: &'static str,
    pub network_old: &'static str,
    pub network_near: &'static str,
    pub add: &'static str,
    pub take: &'static str,
    /// As partes da tela de opções, e o nome da lista delas para o leitor de tela.
    pub parts: [&'static str; 6],
    pub parts_list: &'static str,
    pub window_title: &'static str,
    pub theme: &'static str,
    /// O do Windows, o claro e o escuro.
    pub themes: [&'static str; 3],
    pub text_size: &'static str,
    /// Aumentar, diminuir e voltar ao normal.
    pub zooms: [&'static str; 3],
    pub new_window: &'static str,
    /// O submenu das janelas e das abas, o nome da tira para um leitor de tela e os comandos dela.
    pub windows: &'static str,
    pub tabs_title: &'static str,
    pub tabs: [&'static str; 5],
    /// O que se liga e desliga, na ordem de `Taste`, e o nome da lista de sugestões para um leitor de tela.
    pub tastes: [&'static str; 11],
    pub hints_title: &'static str,
    /// O painel de pastas: o nome que um leitor de tela diz, a primeira linha, um disco sem nome e as pastas que não couberam, com o asterisco no lugar da quantidade.
    pub tree_title: &'static str,
    pub all_folders: &'static str,
    pub disk: &'static str,
    pub more_folders: &'static str,
    /// Onde a árvore começa no Linux.
    pub home_folder: &'static str,
    pub file_system: &'static str,
    /// As pastas de favoritos. O asterisco é o lugar do nome da pasta, na frase que um leitor de tela diz.
    pub folder_button: &'static str,
    pub no_folder: &'static str,
    pub new_folder: &'static str,
    pub new_folder_name: &'static str,
    pub folder_row: &'static str,
    pub folder_note: &'static str,
    pub folder_taken: &'static str,
    pub folder_undone: &'static str,
    /// O submenu do que se escolhe sobre a janela, e o que há em volta do ícone perto do relógio.
    pub frame: &'static str,
    /// O do que se escolhe sobre a lista, e o do jeito de escrever os tamanhos, na ordem de `Units`.
    pub list: &'static str,
    pub unit: &'static str,
    pub units: [&'static str; 4],
    pub full_screen: &'static str,
    /// Os títulos de Opções para o que aparece na janela e para o que o clique faz.
    pub shown_title: &'static str,
    pub mouse_title: &'static str,
    /// No lugar da lista, quando ela só aparece depois de se escrever alguma coisa.
    pub idle: &'static str,
    pub icon_title: &'static str,
    /// Quando não há onde o ícone aparecer.
    pub icon_lost: &'static str,
    /// O que o Snout põe em outros programas.
    pub outside_title: &'static str,
    pub icon_open: &'static str,
    pub icon_new: &'static str,
    pub icon_options: &'static str,
    pub icon_exit: &'static str,
    /// A tela dos atalhos. O asterisco é a tecla, e o `#`, o comando que já a tem.
    pub shortcuts: &'static str,
    pub shortcuts_title: &'static str,
    pub shortcuts_about: &'static str,
    pub shortcuts_change: &'static str,
    pub shortcuts_find: &'static str,
    pub shortcuts_none: &'static str,
    pub shortcuts_unset: &'static str,
    pub shortcuts_hint: &'static str,
    pub shortcuts_factory: &'static str,
    pub shortcuts_factory_none: &'static str,
    pub shortcuts_also: &'static str,
    pub shortcuts_used: &'static str,
    /// Aqui o asterisco é o comando que ficou sem.
    pub shortcuts_lost: &'static str,
    pub shortcuts_plain: &'static str,
    pub shortcuts_fixed: &'static str,
    pub restore: &'static str,
    pub restore_all: &'static str,
    pub restore_ask: &'static str,
    pub restore_body: &'static str,

    pub help_title: &'static str,
    /// Como se busca e o que fazer com os exemplos.
    pub help_notes: [&'static str; 2],
    /// Dois grupos para cada coluna da tela, e um que junta vários termos.
    pub lessons: [Lesson; 5],
    pub help_keys: &'static str,
    pub help_keys_bare: &'static str,
    pub about_body: &'static str,

    pub item: &'static str,
    pub items: &'static str,
    pub folder_out: &'static str,
    pub folders_out: &'static str,
    /// Quantos estão escolhidos e quantos a busca achou.
    pub chosen: &'static str,
    pub open_many: &'static str,
    pub open_many_body: &'static str,
    pub reveal_many: &'static str,
    pub reveal_many_body: &'static str,
    pub link_many: &'static str,
    pub link_many_body: &'static str,
    pub link_go: &'static str,
    pub delete_many: &'static str,
    /// O espaço que eles ocupam e os nomes.
    pub delete_many_body: &'static str,
    pub and_more: &'static str,
    pub too_many: &'static str,
    pub too_many_body: &'static str,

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

/// Um grupo de exemplos da ajuda: cada busca com o que ela acha.
pub struct Lesson {
    pub title: &'static str,
    pub examples: &'static [(&'static str, &'static str)],
}

static PORTUGUESE: Text = Text {
    hint: "Buscar arquivos e pastas",
    offline: "O serviço do Snout não está rodando.",
    busy: "Lendo os discos…",
    nothing: "Nada encontrado.",
    nothing_there: "Nenhum disco está na busca. Para pôr um de volta, vá em Opções, Discos….",
    nothing_in: "Nada encontrado em *.",
    unclear: "Não entendi “*”. Aperte # para ver exemplos.",
    unclear_bare: "Não entendi “*”. Há exemplos no menu Ajuda.",
    mixed: "“*” não tem resposta: o que depende de abrir os arquivos não se junta a outros termos por |, ! ou contém:, nem a repetidos: ou máximo:.",
    looking: "Lendo os arquivos: * de #",
    unread: "1 não pôde ser lido",
    unread_many: "* não puderam ser lidos",
    look_failed: "Não deu para ler o conteúdo dos arquivos. Busque de novo.",
    no_reader: "o leitor de documentos do Windows não abriu",
    nothing_read: "Nada encontrado no que deu para ler",
    own_fields: [
        "Aberturas",
        "Aberto em",
        "Largura",
        "Altura",
        "Dimensões",
        "Taxa de bits",
        "CRC-32",
        "MD5",
        "SHA-1",
        "SHA-256",
    ],
    decimal: ",",
    turns: [
        "Normal",
        "Espelhada",
        "Girada 180 graus",
        "Espelhada e girada 180 graus",
        "Espelhada e girada 90 graus à esquerda",
        "Girada 90 graus à direita",
        "Espelhada e girada 90 graus à direita",
        "Girada 90 graus à esquerda",
    ],
    more_columns: "Ma&is colunas…",
    more_title: "Mais colunas",
    more_note: if IS_UNIX {
        "O que cada arquivo diz de si mesmo. Cada coluna aparece assim que é marcada."
    } else {
        "O que o Windows sabe dizer de cada arquivo. Cada coluna aparece assim que é marcada."
    },
    more_keys: if IS_UNIX {
        "Enter marca e desmarca. Para buscar: prop:System.Author:ana"
    } else {
        "Espaço marca e desmarca. O nome à direita serve na busca: prop:System.Author:ana"
    },
    more_find: "Procurar uma coluna",
    more_none: "Nenhuma coluna com esse nome.",
    more_full: "Já há * destas colunas. Desmarque uma para pôr outra.",
    more_failed: "O Windows não disse quais são as propriedades. Feche e tente de novo.",
    more_checked: "*, marcada",
    rename_title: "Renomear vários",
    rename_name: "Nome novo",
    rename_insert: "Inserir…",
    rename_note: "O que está entre < e > muda de um item para o outro. A extensão continua a mesma.",
    rename_swap: "Trocar no nome",
    rename_with: "Por",
    rename_regex: "Expressão regular, com $1 para os grupos",
    rename_whole: "Trocar também na extensão",
    rename_go: "Renomear",
    rename_pieces: [
        ("Nome", "<nome>"),
        ("Nome em maiúsculas", "<nome:maiúsculas>"),
        ("Nome em minúsculas", "<nome:minúsculas>"),
        ("Nome com iniciais maiúsculas", "<nome:título>"),
        ("As 8 primeiras letras do nome", "<nome:1-8>"),
        ("As 4 últimas letras do nome", "<nome:-4>"),
        ("Numeração: 1, 2, 3", "<1>"),
        ("Numeração: 001, 002, 003", "<001>"),
        ("Data de modificação", "<data>"),
        ("Hora da modificação", "<hora>h<minuto>"),
        ("Pasta em que ele está", "<pasta>"),
        ("Extensão", ".<ext>"),
    ],
    rename_spoken: "* passa a ser #",
    rename_none: "Nenhum nome muda",
    rename_one: "1 nome vai mudar",
    rename_count: "* nomes vão mudar",
    rename_piece: "Não entendi “*”. O botão Inserir mostra as partes que existem.",
    rename_find: "Não entendi a expressão, ou ela demora demais.",
    rename_flaw: "“*”: #",
    flaw_empty: "o nome novo ficou vazio",
    flaw_letter: "o Windows não aceita * num nome",
    flaw_control: "o nome novo tem uma letra invisível que o Windows não aceita",
    flaw_reserved: "o Windows guarda esse nome para aparelhos",
    flaw_long: "o nome novo passa de 255 letras",
    flaw_twice: "outro dos escolhidos ficaria com o mesmo nome",
    flaw_taken: "já existe um item com esse nome na pasta",
    rename_most: "Escolha até * itens de cada vez.",
    renamed_one: "1 item renomeado",
    renamed_many: "* itens renomeados",
    rename_failed: "Nenhum item foi renomeado",
    rename_failed_body: "O Windows não conseguiu mudar o nome de “*”. Ele pode estar aberto em outro programa, ou a pasta pode não aceitar mudanças.\n\nOs outros continuam com o nome que tinham.",
    rename_taken_body: "O nome que “*” teria já é de outro item da pasta, que ficou como estava.\n\nTodos continuam com o nome que tinham.",
    rename_broken: "Alguns itens ficaram com o nome novo",
    rename_broken_body: "O Windows não conseguiu mudar o nome de “*”, nem devolver o nome antigo a todos os que já tinham mudado.\n\nCtrl+Z numa janela do Explorer desfaz o que mudou.",
    cli_help: if IS_UNIX {
        include_str!("linux/ajuda-pt.txt")
    } else {
        "\
Uso: snout-cli [opções] [busca]

A busca é a mesma da janela: snout-cli ext:pdf \"nota fiscal\" data:hoje
Um texto entre aspas, com espaço no meio, é procurado inteiro.

O que procurar
  -path <pasta>          só dentro desta pasta; um ponto é a pasta de agora
  -filter <tipo>         pasta, documento, imagem, vídeo, áudio, compactado,
                         programa, código ou outro
  /ad  /a-d              só pastas, ou só arquivos; /ah-s pede os ocultos que
                         não são do sistema, com as letras do dir
  -parent <pasta>        só o que está direto nesta pasta
  -r <expressão>         uma expressão regular, como -r \"^img_\\d+\"
  -i -a -w -p            conta maiúsculas, conta acentos, só palavras inteiras
                         ou olha o caminho inteiro
  -search <texto>        a busca inteira num texto só, como na janela
  -all                   também as pastas que as opções deixam de fora
  -filelist <arquivo>    numa lista guardada, e não no computador

Em que ordem e quantos
  -sort <coluna>         name, path, size, date, ext, type, attributes,
                         date-created, date-accessed, date-recently-changed
                         ou uma propriedade, como width
  -ascending -descending
  -n <número>            no máximo tantos
  -offset <número>       pula os primeiros

O que mostrar
  -name -folder -ext -type -size -date -dc -da -rc -attributes
                         as colunas, na ordem em que aparecem. Também as
                         propriedades, como -width, -artist e -md5
  -columns <a,b,c>       as mesmas, numa lista só
  -csv -tsv -json        o formato, no lugar de texto
  -export-csv <arquivo>  grava num arquivo; também -export-tsv, -export-json,
                         -export-txt e -export-efu, uma lista do Everything
  -no-header             sem a linha de títulos
  -utf8                  a saída em UTF-8, e não na página de código do
                         terminal
  -get-result-count      só quantos são
  -get-total-size        só quanto ocupam, em bytes
  -no-result-error       termina com 9 se não achar nada

  -help  -version

Termina com 0 se deu certo, 1 se falhou, 6 se não entendeu o pedido e 8 se o
serviço do Snout não está rodando.
"
    },
    cli_option: "Não conheço a opção *. Veja as que existem com -help.",
    cli_value: "Falta um valor que sirva para *. Veja um exemplo com -help.",
    cli_unclear: "Não entendi “*”.",
    cli_failed: "Não deu certo: *",
    locale: "pt_BR",
    results: "Resultados",
    starred: "Guardada nos favoritos",
    unstarred: "Tirada dos favoritos",
    binned: ["1 item foi para a Lixeira", "* itens foram para a Lixeira"],
    erased: ["1 item excluído de vez", "* itens excluídos de vez"],
    no_trash: "Este disco não tem Lixeira",
    no_trash_body: "O que está nele só pode ser excluído de vez, e não há como voltar atrás.\n\n#",
    in_trash: "Já está na Lixeira",
    in_trash_body: "O que está nela só pode ser excluído de vez, e não há como voltar atrás.\n\n#",
    trash_many_body: "Eles vão para a Lixeira e ocupam *.\n\n#",
    erase_one: "Excluir de vez?",
    erase_many: "Excluir * itens de vez?",
    erase_body: "Não passa pela Lixeira, e não há como voltar atrás.",
    undeleted: ["1 item não foi excluído", "* itens não foram excluídos"],
    unrenamed: "O nome não mudou",
    name_taken: "Já existe um item com o nome “*” nesta pasta.",
    denied: "Sua conta não pode mudar o que está nesta pasta.",
    read_only: "Este disco só pode ser lido.",
    name_long: "O nome é comprido demais.",
    name_wrong: "Este disco não aceita esse nome.",
    has_disk: "Há um disco dentro desta pasta, e tudo o que está nele iria junto. Ejete o disco antes.",
    system_said: "O sistema respondeu: *",
    no_pages: "para ler PDFs, instale o bubblewrap e o poppler-utils",
    no_terminal: "Nenhum programa de terminal foi encontrado.",
    unopened: "Nenhum programa abriu *.",
    carrying: ["Copiando…", "Movendo…"],
    carrying_part: "*% de #",
    stop_carrying: "Parar de copiar ou mover",
    carry_busy: "Espere a cópia que já está em andamento.",
    copied: ["1 item copiado para #", "* itens copiados para #"],
    moved: ["1 item movido para #", "* itens movidos para #"],
    halted: ["A cópia parou antes do fim", "A mudança parou antes do fim"],
    uncarried: ["O item não foi copiado", "O item não foi movido"],
    uncarried_many: ["Nem tudo foi copiado", "Nem tudo foi movido"],
    unmoved_note: "O que não foi movido continua onde estava.",
    clash_one: "“*” já existe em #",
    clash_many: "* itens já existem em #",
    clash_note: "Com os dois, o que chega ganha um número no nome. Ao substituir, o que já está lá vai para a Lixeira.",
    clash_both: "Manter os dois",
    clash_replace: "Substituir",
    why_inside: "Uma pasta não pode ir para dentro dela mesma.",
    why_unread: "Sua conta não pode abrir este item.",
    why_special: "Não é um arquivo nem uma pasta.",
    why_no_trash: "O que já estava lá não pode ir para a Lixeira.",
    why_full: "O disco ficou cheio.",
    why_not_mine: "O item é de outra conta.",
    flaw_sign: "um nome não pode ter *",
    flaw_dots: "esse nome já quer dizer uma pasta",
    flaw_big: "o nome novo passa do tamanho que o disco aceita",
    rename_failed_here: "O nome de “*” não mudou. #\n\nOs outros continuam com o nome que tinham.",
    rename_broken_here: "O nome de “*” não mudou. #\n\nAlguns dos outros já tinham mudado, e não deu para devolver o nome antigo a todos.",
    folder: "Pasta",
    folder_wrong: "Esta pasta não existe.",
    unlinked: "O atalho não foi criado",
    with_find: "Procurar um programa",
    with_none: "Nenhum programa com esse nome",
    with_usual: "O de sempre para este tipo",
    with_known: "Conhece este tipo",
    no_desktop: "Não há uma pasta para a área de trabalho nesta conta.",
    root: "Raiz",

    bar: [
        "&Arquivo",
        "&Editar",
        "E&xibir",
        "&Pesquisar",
        "&Favoritos",
        "Aj&uda",
    ],
    open: "&Abrir",
    open_with: "A&brir com…",
    reveal: "&Mostrar na pasta",
    cut: "&Recortar",
    copy: "&Copiar",
    copy_to: "Cop&iar para…",
    move_to: "Mo&ver para…",
    copy_into: "Copiar * para",
    copy_here: "Copiar para cá",
    move_into: "Mover * para",
    move_here: "Mover para cá",
    nothing_to_move: "Nada para mover",
    nothing_to_move_body: "O que você escolheu já está nessa pasta.",
    copy_name: "Copiar &nome",
    copy_path: "Copiar camin&ho",
    copy_more: "Copiar outros &dados",
    copy_folder: "&Pasta onde está",
    copy_stem: "Nome &sem a extensão",
    copy_table: "&Linha, com as colunas da lista",
    terminal: "Abrir o terminal aq&ui",
    web_language: "pt-BR",
    web_line: "Busca pelo &navegador…",
    web_title: "Busca pelo navegador",
    web_about: "Para procurar pelo celular ou por outro programa.",
    web_on: "Responder a buscas feitas num navegador",
    web_open: "Também a outros aparelhos da rede, com senha",
    web_port: "Porta",
    web_password: "Senha",
    web_keep: "Já há uma senha. Escreva outra só para trocar.",
    web_least: "A senha precisa ter de 8 a 128 letras.",
    web_need: "Escreva uma senha para responder a outros aparelhos.",
    web_short: "Esta senha é curta. Use pelo menos 8 letras.",
    web_long: "Esta senha é comprida demais. Tire algumas letras.",
    web_bad_port: "A porta é um número de 1024 a 65535.",
    web_taken: "Outro programa já usa a porta *.",
    web_where: "O endereço é *",
    web_is_off: "Desligada.",
    web_note: "Mostra nomes, pastas, tamanhos e datas, e nunca o que há dentro dos arquivos.",
    web_net: "Na rede, a senha viaja sem proteção. Use só na de casa.",
    web_save: "Salvar",
    web_go: "Abrir",
    web_failed: "Não deu para começar: *",
    web_enter: "Entrar",
    web_leave: "Sair",
    web_wrong: "A senha não é essa.",
    web_wait: "Espere um pouco e tente de novo.",
    web_locked: "É preciso entrar com a senha.",
    web_search: "Buscar",
    web_previous: "Anteriores",
    web_next: "Próximos",
    web_content: "Pelo navegador só dá para buscar pelo nome, pela pasta, pelo tamanho e pela data.",
    web_missing: "Esta página não existe.",
    web_other: "Sem senha, só a conta que ligou esta busca pode usá-la.",
    web_refused: "O Snout não responde a este endereço.",
    web_odd: "Não deu para entender o pedido.",
    web_broken: "A busca parou no meio do caminho. Tente de novo.",
    dates_line: "Mudar as &datas…",
    dates_title: "Mudar as datas",
    dates_many: "* itens escolhidos",
    dates_names: ["Modificado em", "Criado em", "Aberto pela última vez em"],
    dates_note: "O que ficar em branco ou como está não muda.",
    dates_undo: "O Ctrl+Z do Explorer não desfaz esta mudança.",
    dates_wrong: "Escreva a data como *.",
    dates_go: "Mudar",
    dated: "Datas mudadas em 1 item",
    dated_many: "Datas mudadas em * itens",
    dates_failed: "Nem todas as datas mudaram",
    dates_failed_one: "“*” ficou como estava. #",
    dates_failed_many: "“*” e mais % ficaram como estavam. #",
    link: "Criar a&talho na área de trabalho",
    linked: "Atalho criado na área de trabalho",
    linked_many: "* atalhos criados na área de trabalho",
    rename: "R&enomear",
    delete: "E&xcluir",
    erase: "Excluir de &vez",
    properties: "&Propriedades",
    more: "Mais opções do &Windows",
    gone: "O item não está mais no lugar",
    too_many_here: "Itens demais para este menu",
    export: "Exportar a &lista…",
    export_title: "Exportar *",
    export_name: "Lista do Snout",
    export_sheet: "Planilha CSV",
    export_paths: "Texto com um caminho por linha",
    exporting: "Exportando…",
    exporting_columns: "Lendo as colunas de cada arquivo: * de *",
    stop_export: "Pa&rar a exportação",
    exported: "1 item exportado",
    exported_many: "* itens exportados",
    export_failed: "A lista não foi exportada",
    export_lost: "O serviço do Snout parou de responder no meio do caminho. Espere um pouco e tente de novo.",
    export_efu: "Lista de arquivos, para abrir de novo aqui ou no Everything",
    export_go: "Exportar",
    export_file: "Arquivo",
    export_wrong: "Escreva uma pasta que exista e o nome do arquivo.",
    export_over: "Já existe um arquivo com este nome. Ele será trocado pela lista.",
    open_list: "Abrir uma l&ista…",
    open_list_title: "Abrir uma lista",
    list_types: "Lista de arquivos",
    list_failed: "A lista não foi aberta",
    list_wrong: "“*” não é uma lista de arquivos do Snout nem do Everything.",
    list_missing: "Este arquivo não existe.",
    list_hint: "Buscar em *",
    list_busy: "Lendo a lista…",
    list_of: "Lista guardada em *",
    select_all: "Selecionar &tudo",
    undo: "&Desfazer",
    paste: "C&olar",
    clear: "&Apagar",
    invert: "Inverter &seleção",
    exit: "&Sair",
    filter_bar: "Barra de &filtros",
    preview: "Painel de &visualização",
    preview_empty: "Escolha um arquivo para vê-lo aqui",
    preview_text: "Começo do arquivo",
    preview_page: "Página * de #",
    preview_cut: "Só o começo do texto",
    preview_blank: "Arquivo vazio",
    preview_away: "Só na nuvem: abra para baixar",
    preview_none: "Sem visualização para este arquivo",
    on_top: "&Sempre à frente",
    go_search: "Ir para o campo de &busca",
    help: "&Como buscar",
    about: "&Sobre o Snout",
    filter: "&Filtrar",
    show_columns: "&Colunas",
    show_as: "&Exibir como",
    looks: [
        "&Detalhes",
        "Miniaturas &médias",
        "Miniaturas &grandes",
        "Miniaturas &enormes",
    ],
    sort: "&Ordenar por",
    orders: [
        "&Nome",
        "&Pasta",
        "T&amanho",
        "&Data de modificação",
        "&Extensão",
        "&Tipo",
        "Data de cr&iação",
        "Últim&o acesso",
        "Atri&butos",
        "Últi&ma mudança",
    ],
    ascending: "&Crescente",
    descending: "Dec&rescente",
    columns: [
        "&Nome",
        "&Pasta",
        "&Tipo",
        "T&amanho",
        "&Modificado",
        "&Criado",
        "Ac&essado",
        "Ú&ltima mudança",
        "Atri&butos",
    ],
    filters: [
        "&Tudo",
        "&Pastas",
        "&Documentos",
        "&Imagens",
        "&Vídeos",
        "Á&udio",
        "&Compactados",
        "P&rogramas",
        "Códi&go",
    ],
    other_filters: "Mais",
    history: "&Histórico",
    no_history: "Nenhuma busca ainda",
    keep_history: "&Guardar as buscas",
    clear_history: "&Limpar o histórico",
    outside: "&Fora da janela",
    in_explorer: "“&Pesquisar aqui” nas pastas do Explorer",
    in_terminal: "“snout-cli” em qualquer &terminal",
    explorer_line: "Pesquisar aqui com o Snout",
    keep_runs: "&Contar o que é aberto",
    clear_runs: "&Zerar as aberturas",
    add_favorite: "&Adicionar aos favoritos",
    remove_favorite: "&Tirar dos favoritos",
    no_favorites: "Nenhum favorito ainda",
    full_favorites: "Já são * favoritos",
    full_favorites_body: "É o máximo. Em Organizar favoritos, no mesmo menu, tire um que você não usa mais e tente de novo.",
    organize: "&Organizar favoritos…",
    organize_title: "Organizar favoritos",
    organize_note: "Eles aparecem no menu Favoritos nesta ordem.",
    organize_keys: "F2 muda o nome, Alt+↑ e Alt+↓ mudam a ordem, e Del tira. De uma pasta, tira só ela.",
    move_up: "Subir",
    move_down: "Descer",
    name_title: "Nome",
    name_note: "Em branco, o menu mostra a própria busca.",
    by_size: "Ta&manho",
    by_date: "Data de m&odificação",
    sizes: [
        ("&Qualquer tamanho", ""),
        ("&Vazio", "tamanho:0"),
        ("&Menos de 1 MB", "tamanho:<1mb"),
        ("Mais de &10 MB", "tamanho:>10mb"),
        ("Mais de 1&00 MB", "tamanho:>100mb"),
        ("Mais de 1 &GB", "tamanho:>1gb"),
        ("Mais de 10 G&B", "tamanho:>10gb"),
    ],
    dates: [
        ("&Qualquer data", ""),
        ("&Hoje", "data:hoje"),
        ("&Ontem", "data:ontem"),
        ("Últimos &7 dias", "data:7dias"),
        ("Últimos &30 dias", "data:30dias"),
        ("Este &mês", "data:mês"),
        ("Este &ano", "data:ano"),
    ],
    by_others: "Outras datas &e atributos",
    others: [
        "Data de &criação",
        "Último &acesso",
        "Última &mudança",
        "A&tributos",
    ],
    created: [
        ("&Qualquer data", ""),
        ("&Hoje", "criação:hoje"),
        ("&Ontem", "criação:ontem"),
        ("Últimos &7 dias", "criação:7dias"),
        ("Últimos &30 dias", "criação:30dias"),
        ("Este &mês", "criação:mês"),
        ("Este &ano", "criação:ano"),
    ],
    accessed: [
        ("&Qualquer data", ""),
        ("&Hoje", "acesso:hoje"),
        ("&Ontem", "acesso:ontem"),
        ("Últimos &7 dias", "acesso:7dias"),
        ("Últimos &30 dias", "acesso:30dias"),
        ("Este &mês", "acesso:mês"),
        ("Este &ano", "acesso:ano"),
    ],
    seen: [
        ("&Qualquer data", ""),
        ("Últimos &10 minutos", "mudou:10min"),
        ("Última h&ora", "mudou:1hora"),
        ("&Hoje", "mudou:hoje"),
        ("Últimos &7 dias", "mudou:7dias"),
        ("Últimos &30 dias", "mudou:30dias"),
        ("&Tudo o que mudou", "mudou:!desconhecida"),
    ],
    attributes: [
        ("&Qualquer atributo", ""),
        ("&Ocultos", "atributos:oculto"),
        ("&Somente leitura", "atributos:somenteleitura"),
        ("Do sis&tema", "atributos:sistema"),
        ("&Comprimidos", "atributos:comprimido"),
        ("C&riptografados", "atributos:criptografado"),
        ("&Links", "atributos:link"),
    ],
    repeated: ("&Arquivos repetidos", "repetidos:"),
    comparing: "Comparar os &nomes",
    comparing_title: "Comparar os nomes, nesta aba e nas próximas",
    manners: [
        "Diferenciar &maiúsculas",
        "Diferenciar &acentos",
        "&Palavra inteira",
        "Procurar no &caminho todo",
        "&Expressão regular",
    ],
    manners_on: [
        "maiúsculas contam",
        "acentos contam",
        "palavra inteira",
        "caminho todo",
        "expressão regular",
    ],
    latest: "Mudança&s recentes…",
    latest_title: "Mudanças recentes",
    latest_note: "O que foi criado, renomeado, movido ou apagado nos discos NTFS, nas pastas que você pode abrir.",
    latest_find: "Procurar no nome e na pasta",
    latest_all: "Mostrar também as pastas do Windows e dos programas",
    latest_reading: "Lendo o diário dos discos…",
    latest_none: "Nenhuma mudança.",
    latest_one: "1 mudança",
    latest_many: "* mudanças",
    latest_most: "As * mais novas",
    latest_keys: "Enter mostra na pasta, Ctrl+C copia o caminho, F5 lê de novo.",
    latest_renamed: "era *, em #",
    latest_moved: "#, veio de *",
    latest_note_here: "O que foi criado, renomeado, movido ou apagado com o serviço ligado, nas pastas que você pode abrir.",
    latest_all_here: "Mostrar também as pastas do sistema e as escondidas",
    latest_reading_here: "Lendo as mudanças…",
    latest_gone: "Nem o item nem a pasta dele estão mais lá.",
    latest_events: [
        "Criado",
        "Renomeado",
        "Movido",
        "Na Lixeira",
        "Restaurado",
        "Apagado",
    ],
    drives: "Dis&cos na busca…",
    drives_open: "Discos…",
    drives_title: "Discos na busca",
    drives_about: "Um disco pode sair da busca e voltar quando você quiser.",
    drives_notes: [
        "O índice é um só para todos os usuários deste computador.",
        "Por isso o Windows pede um administrador para mudar qualquer coisa aqui.",
    ],
    drives_put: "Pôr de volta",
    drives_again: "Ler de novo",
    drives_asking: "Esperando a confirmação do Windows…",
    drives_left: "O disco saiu da busca de todos. Os arquivos dele continuam como estão.",
    drives_back: "O disco volta para a busca assim que a leitura terminar.",
    drives_reading: "Lendo todos os discos de novo. Até lá a busca usa o índice de antes.",
    drives_standing: ["Na busca", "Lendo…", "Não deu para ler", "Fora da busca"],
    drives_root: "Disco do sistema (/)",
    drives_note_here: "Por isso o sistema pede a senha de um administrador para mudar qualquer coisa aqui.",
    drives_asking_here: "Esperando a confirmação do sistema…",
    drives_by_hand: "O sistema não pediu a senha. O comando para um terminal foi copiado.",
    inside: ("Te&xto dentro dos arquivos…", "conteúdo:\"\""),
    kinds: [
        "Pasta",
        "Documento *",
        "Imagem *",
        "Vídeo *",
        "Áudio *",
        "Compactado *",
        "Programa *",
        "Código *",
        "Arquivo *",
    ],

    options: "&Opções…",
    options_title: "Opções do Snout",
    key_title: "Abrir o Snout de qualquer lugar",
    key_note: if IS_UNIX {
        "Com uma combinação, um processo de menos de 1 MB espera por ela."
    } else {
        "Com uma combinação, um processo de cerca de 1,5 MB espera por ela."
    },
    key_none: "Nenhuma combinação",
    key_hint: if IS_UNIX {
        "Aperte as teclas juntas, como Ctrl + Alt + S."
    } else {
        "Clique no campo e aperte as teclas juntas, como Ctrl + Alt + S."
    },
    key_ready: "* abre o Snout, mesmo com ele fechado.",
    key_wrong: "Use uma letra, um número, uma tecla de F1 a F24 ou o espaço.",
    key_few: if IS_UNIX {
        "* é pouco: aperte duas das teclas Ctrl, Alt e Shift, ou a Super."
    } else {
        "* é pouco: aperte duas das teclas Ctrl, Alt e Shift."
    },
    key_types: "Neste teclado, * escreve “#”.",
    key_taken: "* já está com outro programa.",
    key_menu: "Abrir de &qualquer lugar…",
    key_asking: "Esperando o ambiente aceitar *.",
    key_system: "O GNOME guarda este atalho, e nenhum processo espera por ele. Ele aparece também nas Configurações, em Teclado.",
    key_unset: "O ambiente aceitou o pedido, mas é nas preferências dele que se escolhe a tecla. Procure por Snout nos atalhos.",
    key_lost: "Este ambiente não deixa um programa ficar com uma tecla. Nas preferências dele, crie um atalho para o comando snout --call.",
    space_bar: "Espaço",
    without_title: "Pastas fora da busca",
    without_open: "Pastas &fora da busca…",
    without_pick: "Qual pasta fica fora da busca?",
    without_go: "Deixar de fora",
    without_note: "Somem dos resultados, mas continuam no disco como estão.",
    without_none: "Nenhuma pasta de fora",
    without_old: "Esta pasta já estava de fora.",
    without_full: "Já são * pastas, e é o máximo.",
    without_far: "Esta pasta fica na rede e já não aparecia nas buscas.",
    network_title: "Pastas de rede",
    network_note: "São lidas com a sua permissão e só aparecem nas suas buscas.",
    network_none: "Nenhuma pasta de rede",
    network_new: "Os arquivos entram na busca assim que a leitura terminar.",
    network_old: "Esta pasta já estava na lista.",
    network_near: "Esta pasta fica neste computador, e a busca já passa por ela.",
    add: "Adicionar…",
    take: "Tirar",
    parts: [
        "Geral",
        "Janela",
        "Lista",
        "Busca",
        "Pastas",
        "Fora da janela",
    ],
    parts_list: "Partes",
    window_title: "Janela",
    theme: "&Tema",
    themes: [
        if IS_UNIX {
            "O do &sistema"
        } else {
            "O do &Windows"
        },
        "&Claro",
        "&Escuro",
    ],
    text_size: "Tamanho do te&xto",
    zooms: ["&Aumentar", "&Diminuir", "&Normal"],
    new_window: "Nova &janela",
    windows: "&Janelas e abas",
    tabs_title: "Abas",
    tabs: [
        "&Nova aba",
        "&Fechar aba",
        "&Reabrir aba fechada",
        "&Próxima aba",
        "Aba &anterior",
    ],
    tastes: [
        "&Sugerir ao digitar",
        "Í&cone perto do relógio",
        "&Fechar guarda a janela no ícone",
        "&Painel de pastas",
        "Linhas a&lternadas",
        "Abrir com &um clique",
        "Duplo clique em Pasta abre a &pasta",
        "Mostrar resultados só ao &buscar",
        "&Limpar a busca ao fechar ou minimizar",
        "Barra de &menus (Alt a mostra)",
        "&Rodapé",
    ],
    hints_title: "Buscas do histórico",
    tree_title: "Pastas",
    all_folders: "Todas as pastas",
    disk: "Disco local",
    more_folders: "e mais * pastas",
    home_folder: "Pasta pessoal",
    file_system: "Sistema de arquivos",
    folder_button: "Pasta…",
    no_folder: "&Fora de pastas",
    new_folder: "&Nova pasta",
    new_folder_name: "Nova pasta",
    folder_row: "pasta *",
    folder_note: "A pasta some quando o último favorito sai dela.",
    folder_taken: "Já existe uma pasta com esse nome.",
    folder_undone: "A pasta saiu, e os favoritos dela ficaram.",
    frame: "&Janela",
    list: "L&ista",
    unit: "&Unidade do tamanho",
    units: ["&Automática", "&Bytes", "&KB", "&MB"],
    full_screen: "Te&la cheia",
    shown_title: "À mostra",
    mouse_title: "Mouse",
    idle: "Escreva para buscar.",
    icon_title: "Perto do relógio",
    icon_lost: "Este ambiente não mostra o ícone de outros programas. No GNOME, isso depende da extensão AppIndicator.",
    outside_title: "Em outros programas",
    icon_open: "&Abrir o Snout",
    icon_new: "&Nova janela",
    icon_options: "&Opções…",
    icon_exit: "&Sair",
    shortcuts: "&Atalhos de teclado…",
    shortcuts_title: "Atalhos de teclado",
    shortcuts_about: "Cada comando dos menus pode ter a tecla que você quiser.",
    shortcuts_change: "Mudar…",
    shortcuts_find: "Procurar um comando",
    shortcuts_none: "Nenhum comando com esse nome",
    shortcuts_unset: "Sem atalho",
    shortcuts_hint: "Clique no campo e aperte as teclas juntas.",
    shortcuts_factory: "De fábrica: *.",
    shortcuts_factory_none: "De fábrica ele não tem atalho.",
    shortcuts_also: "Também vale *.",
    shortcuts_used: "* já é de “#”. Aperte de novo para trocar.",
    shortcuts_lost: "“*” ficou sem atalho.",
    shortcuts_plain: "* serve para digitar. Junte Ctrl ou Alt.",
    shortcuts_fixed: "* já tem outra função, que não muda.",
    restore: "Restaurar",
    restore_all: "Restaurar todos",
    restore_ask: "Restaurar todos os atalhos?",
    restore_body: "Cada comando volta à tecla que veio de fábrica, e as que você escolheu se perdem.",

    help_title: "Como buscar",
    help_notes: [
        "Escreva pedaços do nome; maiúsculas e acentos não importam. Com um espaço entre dois termos, valem os dois.",
        "Clique num exemplo para experimentar. Depois, Ctrl+Z traz de volta o que você tinha escrito.",
    ],
    lessons: [
        Lesson {
            title: "Palavras do nome",
            examples: &[
                ("foto praia", "tem as duas, em qualquer ordem"),
                ("foto|praia", "tem uma ou outra"),
                ("foto !praia", "tem foto, mas não tem praia"),
                ("\"nota fiscal\"", "tem o trecho exato, com o espaço"),
                ("foto*.jpg", "começa com foto e termina com .jpg"),
            ],
        },
        Lesson {
            title: if IS_UNIX { "Pasta" } else { "Pasta e disco" },
            examples: &[
                (r"fotos\", "tudo o que há dentro da pasta fotos"),
                (r"fotos\ praia", "praia, dentro da pasta fotos"),
                (r"fotos\*.jpg", "os .jpg soltos na pasta fotos"),
                ("c: contrato", "contrato, só no disco C"),
            ],
        },
        Lesson {
            title: "Tipo",
            examples: &[
                ("ext:pdf;docx", "só arquivos PDF e DOCX"),
                ("pasta: foto", "só pastas, com foto no nome"),
                ("arquivo: foto", "só arquivos, com foto no nome"),
                ("repetidos:", "mesmo nome e tamanho de outro"),
            ],
        },
        Lesson {
            title: "Tamanho e data de modificação",
            examples: &[
                ("tamanho:>1gb", "mais de 1 GB; use < para menos"),
                ("tamanho:1mb..5mb", "de 1 a 5 MB"),
                ("data:hoje", "hoje, ou ontem, semana, mês, ano"),
                ("data:7dias", "os últimos 7 dias"),
                ("data:06/2024", "junho de 2024"),
            ],
        },
        Lesson {
            title: "Tudo junto",
            examples: &[
                (
                    "praia ext:jpg data:2024 tamanho:>2mb",
                    "fotos JPG de 2024, com praia no nome e mais de 2 MB",
                ),
                (
                    "<contrato|recibo> criado:2024 conteúdo:\"nota fiscal\"",
                    "um dos dois no nome, criado em 2024, e com nota fiscal no texto",
                ),
            ],
        },
    ],
    help_keys: "Alt+↓ mostra as últimas buscas, e * guarda a atual nos favoritos.",
    help_keys_bare: "Alt+↓ mostra as últimas buscas.",
    about_body: if IS_UNIX {
        "Procura arquivos e pastas enquanto você digita: pelo nome, pela data ou pelo tamanho.\n\nFeito em Rust para gastar pouca memória. Nada do que você procura vai para a internet.\n\nVersão *\nFeito por Thomas Solcia"
    } else {
        "Procura arquivos e pastas enquanto você digita: pelo nome, pela data, pelo tamanho ou pelo texto que há dentro deles.\n\nFeito em Rust para gastar pouca memória. Nada do que você procura vai para a internet.\n\nVersão *\nFeito por Thomas Solcia"
    },

    item: "item",
    items: "itens",
    folder_out: "pasta fora da busca",
    folders_out: "pastas fora da busca",
    chosen: "* de # itens selecionados",
    open_many: "Abrir * itens?",
    open_many_body: "Cada um abre no próprio programa, todos de uma vez.",
    reveal_many: "Abrir * pastas?",
    reveal_many_body: "Os itens estão em pastas diferentes, e cada uma abre numa janela.",
    link_many: "Criar * atalhos?",
    link_many_body: "Cada item selecionado ganha um na área de trabalho.",
    link_go: "Criar",
    delete_many: "Excluir * itens?",
    delete_many_body: "Eles vão para a Lixeira e ocupam *.\n\n#",
    and_more: "e mais *",
    too_many: "São itens demais",
    too_many_body: "Dá para usar até * de uma vez. Selecione menos e tente de novo.",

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
    uninstall_body: "O programa, o serviço, o índice, o histórico, os favoritos e as opções são apagados. Os seus arquivos continuam como estão.",
    remove: "Remover",
    removing: "Removendo…",
    removed: "Snout removido",
    removed_body: "O programa, o serviço e o índice foram apagados deste computador.",

    service: "Snout (busca de arquivos)",
    service_body: "Mantém o índice dos arquivos em dia e responde às buscas da janela do Snout.",
};

static ENGLISH: Text = Text {
    hint: "Search files and folders",
    offline: "The Snout service is not running.",
    busy: "Reading your disks…",
    nothing: "Nothing found.",
    nothing_there: "No disk is in the search. To put one back, go to Options, Disks….",
    nothing_in: "Nothing found in *.",
    unclear: "I don't understand “*”. Press # to see examples.",
    unclear_bare: "I don't understand “*”. The Help menu has examples.",
    mixed: "“*” has no answer: what depends on opening the files can't be joined to other terms by |, ! or child:, nor to dupe: or count:.",
    looking: "Reading files: * of #",
    unread: "1 couldn't be read",
    unread_many: "* couldn't be read",
    look_failed: "Couldn't read what's inside the files. Search again.",
    no_reader: "the Windows document reader didn't start",
    nothing_read: "Nothing found in what could be read",
    own_fields: [
        "Times opened",
        "Last opened",
        "Width",
        "Height",
        "Dimensions",
        "Bit rate",
        "CRC-32",
        "MD5",
        "SHA-1",
        "SHA-256",
    ],
    decimal: ".",
    turns: [
        "Normal",
        "Mirrored",
        "Rotated 180 degrees",
        "Mirrored and rotated 180 degrees",
        "Mirrored and rotated 90 degrees left",
        "Rotated 90 degrees right",
        "Mirrored and rotated 90 degrees right",
        "Rotated 90 degrees left",
    ],
    more_columns: "Mo&re columns…",
    more_title: "More columns",
    more_note: if IS_UNIX {
        "What each file tells about itself. A column shows up as soon as you check it."
    } else {
        "What Windows can tell about each file. A column shows up as soon as you check it."
    },
    more_keys: if IS_UNIX {
        "Enter checks and unchecks. To search: prop:System.Author:ana"
    } else {
        "Space checks and unchecks. Search by the name on the right: prop:System.Author:ana"
    },
    more_find: "Find a column",
    more_none: "No column with that name.",
    more_full: "There are already * of these columns. Uncheck one to add another.",
    more_failed: "Windows didn't say which properties there are. Close this and try again.",
    more_checked: "*, checked",
    rename_title: "Rename several",
    rename_name: "New name",
    rename_insert: "Insert…",
    rename_note: "Whatever is between < and > changes from one item to the next. The extension stays.",
    rename_swap: "Replace in the name",
    rename_with: "With",
    rename_regex: "Regular expression, with $1 for groups",
    rename_whole: "Replace in the extension too",
    rename_go: "Rename",
    rename_pieces: [
        ("Name", "<name>"),
        ("Name in upper case", "<name:upper>"),
        ("Name in lower case", "<name:lower>"),
        ("Name With Capitals", "<name:title>"),
        ("First 8 letters of the name", "<name:1-8>"),
        ("Last 4 letters of the name", "<name:-4>"),
        ("Numbers: 1, 2, 3", "<1>"),
        ("Numbers: 001, 002, 003", "<001>"),
        ("Date modified", "<date>"),
        ("Time modified", "<hour>h<minute>"),
        ("Folder it is in", "<folder>"),
        ("Extension", ".<ext>"),
    ],
    rename_spoken: "* becomes #",
    rename_none: "No name changes",
    rename_one: "1 name will change",
    rename_count: "* names will change",
    rename_piece: "I don't understand “*”. The Insert button shows the parts there are.",
    rename_find: "I don't understand the expression, or it takes too long.",
    rename_flaw: "“*”: #",
    flaw_empty: "the new name is empty",
    flaw_letter: "Windows doesn't allow * in a name",
    flaw_control: "the new name has an invisible letter that Windows doesn't allow",
    flaw_reserved: "Windows keeps that name for devices",
    flaw_long: "the new name is over 255 letters long",
    flaw_twice: "another selected item would get the same name",
    flaw_taken: "there is already an item with that name in the folder",
    rename_most: "Select up to * items at a time.",
    renamed_one: "1 item renamed",
    renamed_many: "* items renamed",
    rename_failed: "No item was renamed",
    rename_failed_body: "Windows couldn't rename “*”. It may be open in another program, or the folder may not allow changes.\n\nThe others still have the names they had.",
    rename_taken_body: "The name “*” would get already belongs to another item in the folder, which was left as it was.\n\nThey all still have the names they had.",
    rename_broken: "Some items were left with the new name",
    rename_broken_body: "Windows couldn't rename “*”, nor give their old names back to all the ones already renamed.\n\nCtrl+Z in an Explorer window undoes the changes.",
    cli_help: if IS_UNIX {
        include_str!("linux/ajuda-en.txt")
    } else {
        "\
Usage: snout-cli [options] [search]

The search is the same as in the window: snout-cli ext:pdf \"tax return\"
date:today
Quoted text with a space in it is searched for as a whole.

What to look for
  -path <folder>         only inside this folder; a dot is the current one
  -filter <type>         folder, document, picture, video, audio, archive,
                         program, code or other
  /ad  /a-d              only folders, or only files; /ah-s asks for hidden
                         ones that are not system, with the letters of dir
  -parent <folder>       only what is right inside this folder
  -r <expression>        a regular expression, such as -r \"^img_\\d+\"
  -i -a -w -p            match case, match accents, whole words only or look
                         at the whole path
  -search <text>         the whole search as one text, as in the window
  -all                   also the folders left out in the options
  -filelist <file>       in a saved list, not on this computer

In what order and how many
  -sort <column>         name, path, size, date, ext, type, attributes,
                         date-created, date-accessed, date-recently-changed
                         or a property, such as width
  -ascending -descending
  -n <number>            at most this many
  -offset <number>       skips the first ones

What to show
  -name -folder -ext -type -size -date -dc -da -rc -attributes
                         the columns, in the order given. Properties work
                         too, such as -width, -artist and -md5
  -columns <a,b,c>       the same, as one list
  -csv -tsv -json        the format, instead of text
  -export-csv <file>     writes to a file; also -export-tsv, -export-json,
                         -export-txt and -export-efu, an Everything list
  -no-header             without the line of titles
  -utf8                  output in UTF-8 rather than in the code page of the
                         terminal
  -get-result-count      just how many there are
  -get-total-size        just the space they take, in bytes
  -no-result-error       ends with 9 if nothing is found

  -help  -version

Ends with 0 if it worked, 1 if it failed, 6 if it didn't understand the
request and 8 if the Snout service is not running.
"
    },
    cli_option: "I don't know the option *. See the ones there are with -help.",
    cli_value: "* needs a value that makes sense. See an example with -help.",
    cli_unclear: "I don't understand “*”.",
    cli_failed: "It didn't work: *",
    locale: "en_US",
    results: "Results",
    starred: "Added to favorites",
    unstarred: "Removed from favorites",
    binned: ["1 item moved to the Trash", "* items moved to the Trash"],
    erased: ["1 item deleted for good", "* items deleted for good"],
    no_trash: "This disk has no Trash",
    no_trash_body: "What's on it can only be deleted for good, and there's no way back.\n\n#",
    in_trash: "It's already in the Trash",
    in_trash_body: "What's in it can only be deleted for good, and there's no way back.\n\n#",
    trash_many_body: "They go to the Trash and take up *.\n\n#",
    erase_one: "Delete for good?",
    erase_many: "Delete * items for good?",
    erase_body: "This skips the Trash, and there's no way back.",
    undeleted: ["1 item wasn't deleted", "* items weren't deleted"],
    unrenamed: "The name didn't change",
    name_taken: "There's already an item named “*” in this folder.",
    denied: "Your account can't change what's in this folder.",
    read_only: "This disk is read-only.",
    name_long: "The name is too long.",
    name_wrong: "This disk doesn't accept that name.",
    has_disk: "There's a disk inside this folder, and everything on it would go too. Eject the disk first.",
    system_said: "The system said: *",
    no_pages: "to read PDFs, install bubblewrap and poppler-utils",
    no_terminal: "No terminal program was found.",
    unopened: "No program opened *.",
    carrying: ["Copying…", "Moving…"],
    carrying_part: "*% of #",
    stop_carrying: "Stop cop&ying or moving",
    carry_busy: "Wait for the copy already under way.",
    copied: ["1 item copied to #", "* items copied to #"],
    moved: ["1 item moved to #", "* items moved to #"],
    halted: [
        "Copying stopped before the end",
        "Moving stopped before the end",
    ],
    uncarried: ["The item wasn't copied", "The item wasn't moved"],
    uncarried_many: ["Not everything was copied", "Not everything was moved"],
    unmoved_note: "Whatever wasn't moved is still where it was.",
    clash_one: "“*” already exists in #",
    clash_many: "* items already exist in #",
    clash_note: "Keeping both gives the incoming item a number. Replacing sends the one already there to the Trash.",
    clash_both: "Keep both",
    clash_replace: "Replace",
    why_inside: "A folder can't go inside itself.",
    why_unread: "Your account can't open this item.",
    why_special: "It's neither a file nor a folder.",
    why_no_trash: "The item already there can't go to the Trash.",
    why_full: "The disk is full.",
    why_not_mine: "The item belongs to another account.",
    flaw_sign: "a name can't have *",
    flaw_dots: "that name already stands for a folder",
    flaw_big: "the new name is longer than the disk allows",
    rename_failed_here: "The name of “*” didn't change. #\n\nThe others still have the names they had.",
    rename_broken_here: "The name of “*” didn't change. #\n\nSome of the others had already changed, and not all of them could get their old name back.",
    folder: "Folder",
    folder_wrong: "This folder doesn't exist.",
    unlinked: "The shortcut wasn't created",
    with_find: "Find a program",
    with_none: "No program with that name",
    with_usual: "Usual one for this type",
    with_known: "Knows this type",
    no_desktop: "This account has no desktop folder.",
    root: "Root",

    bar: ["&File", "&Edit", "&View", "&Search", "F&avorites", "&Help"],
    open: "&Open",
    open_with: "Open &with…",
    reveal: "&Show in folder",
    cut: "Cu&t",
    copy: "&Copy",
    copy_to: "Cop&y to…",
    move_to: "Mo&ve to…",
    copy_into: "Copy * to",
    copy_here: "Copy here",
    move_into: "Move * to",
    move_here: "Move here",
    nothing_to_move: "Nothing to move",
    nothing_to_move_body: "What you selected is already in that folder.",
    copy_name: "Copy &name",
    copy_path: "Copy &path",
    copy_more: "Copy other detai&ls",
    copy_folder: "&Folder it is in",
    copy_stem: "&Name without extension",
    copy_table: "&Row, with the columns in the list",
    terminal: "Open terminal &here",
    web_language: "en",
    web_line: "Search from a &browser…",
    web_title: "Search from a browser",
    web_about: "To search from your phone or from another program.",
    web_on: "Answer searches made in a browser",
    web_open: "Also from other devices on the network, with a password",
    web_port: "Port",
    web_password: "Password",
    web_keep: "There is a password already. Write another only to change it.",
    web_least: "The password needs 8 to 128 letters.",
    web_need: "Write a password to answer other devices.",
    web_short: "This password is short. Use at least 8 letters.",
    web_long: "This password is too long. Take out some letters.",
    web_bad_port: "The port is a number from 1024 to 65535.",
    web_taken: "Another program already uses port *.",
    web_where: "The address is *",
    web_is_off: "Off.",
    web_note: "Shows names, folders, sizes and dates, never what is inside the files.",
    web_net: "The password travels unprotected. Use it only at home.",
    web_save: "Save",
    web_go: "Open",
    web_failed: "Couldn't start: *",
    web_enter: "Sign in",
    web_leave: "Sign out",
    web_wrong: "That is not the password.",
    web_wait: "Wait a moment and try again.",
    web_locked: "Sign in with the password first.",
    web_search: "Search",
    web_previous: "Previous",
    web_next: "Next",
    web_content: "From a browser you can only search by name, folder, size and date.",
    web_missing: "This page does not exist.",
    web_other: "Without a password, only the account that turned this on can use it.",
    web_refused: "Snout does not answer at this address.",
    web_odd: "Couldn't understand the request.",
    web_broken: "The search stopped along the way. Try again.",
    dates_line: "Ch&ange dates…",
    dates_title: "Change dates",
    dates_many: "* items selected",
    dates_names: ["Modified", "Created", "Last opened"],
    dates_note: "Anything left blank or as it is stays the same.",
    dates_undo: "Ctrl+Z in Explorer does not undo this change.",
    dates_wrong: "Write the date like *.",
    dates_go: "Change",
    dated: "Dates changed on 1 item",
    dated_many: "Dates changed on * items",
    dates_failed: "Not every date was changed",
    dates_failed_one: "“*” stayed as it was. #",
    dates_failed_many: "“*” and % more stayed as they were. #",
    link: "Create des&ktop shortcut",
    linked: "Shortcut created on the desktop",
    linked_many: "* shortcuts created on the desktop",
    rename: "Rena&me",
    delete: "&Delete",
    erase: "Delete for &good",
    properties: "P&roperties",
    more: "More W&indows options",
    gone: "This item is no longer there",
    too_many_here: "Too many items for this menu",
    export: "&Export list…",
    export_title: "Export *",
    export_name: "Snout list",
    export_sheet: "CSV spreadsheet",
    export_paths: "Text with one path per line",
    exporting: "Exporting…",
    exporting_columns: "Reading the columns of each file: * of *",
    stop_export: "Stop export&ing",
    exported: "1 item exported",
    exported_many: "* items exported",
    export_failed: "The list was not exported",
    export_lost: "The Snout service stopped answering along the way. Wait a moment and try again.",
    export_efu: "File list, to open again here or in Everything",
    export_go: "Export",
    export_file: "File",
    export_wrong: "Type a folder that exists and a file name.",
    export_over: "A file with this name already exists. The list will replace it.",
    open_list: "Open a &list…",
    open_list_title: "Open a list",
    list_types: "File list",
    list_failed: "The list was not opened",
    list_wrong: "“*” is not a file list from Snout or Everything.",
    list_missing: "This file doesn't exist.",
    list_hint: "Search in *",
    list_busy: "Reading the list…",
    list_of: "List saved on *",
    select_all: "Select &all",
    undo: "&Undo",
    paste: "&Paste",
    clear: "&Delete",
    invert: "&Invert selection",
    exit: "E&xit",
    filter_bar: "&Filter bar",
    preview: "&Preview pane",
    preview_empty: "Choose a file to see it here",
    preview_text: "Start of the file",
    preview_page: "Page * of #",
    preview_cut: "Only the start of the text",
    preview_blank: "Empty file",
    preview_away: "Only in the cloud: open it to download",
    preview_none: "No preview for this file",
    on_top: "&Always on top",
    go_search: "Go to the search &box",
    help: "How to &search",
    about: "&About Snout",
    filter: "&Filter",
    show_columns: "&Columns",
    show_as: "&View as",
    looks: [
        "&Details",
        "&Medium thumbnails",
        "&Large thumbnails",
        "&Huge thumbnails",
    ],
    sort: "Sort &by",
    orders: [
        "&Name",
        "&Folder",
        "&Size",
        "Date &modified",
        "&Extension",
        "&Type",
        "Date &created",
        "&Last access",
        "Attri&butes",
        "Last chan&ge",
    ],
    ascending: "&Ascending",
    descending: "&Descending",
    columns: [
        "&Name",
        "&Folder",
        "&Type",
        "&Size",
        "&Modified",
        "&Created",
        "&Accessed",
        "&Last change",
        "Attri&butes",
    ],
    filters: [
        "&All",
        "&Folders",
        "&Documents",
        "&Pictures",
        "&Videos",
        "A&udio",
        "A&rchives",
        "Pro&grams",
        "&Code",
    ],
    other_filters: "More",
    history: "&History",
    no_history: "No searches yet",
    keep_history: "&Keep searches",
    clear_history: "&Clear history",
    outside: "O&utside the window",
    in_explorer: "“&Search here” on Explorer folders",
    in_terminal: "“snout-cli” in any &terminal",
    explorer_line: "Search here with Snout",
    keep_runs: "Count what is &opened",
    clear_runs: "&Reset open counts",
    add_favorite: "&Add to favorites",
    remove_favorite: "&Remove from favorites",
    no_favorites: "No favorites yet",
    full_favorites: "You already have * favorites",
    full_favorites_body: "That's the limit. Choose Organize favorites in the same menu, remove one you no longer use and try again.",
    organize: "&Organize favorites…",
    organize_title: "Organize favorites",
    organize_note: "They appear in the Favorites menu in this order.",
    organize_keys: "F2 renames, Alt+↑ and Alt+↓ change the order, and Del removes. On a folder, only the folder.",
    move_up: "Move up",
    move_down: "Move down",
    name_title: "Name",
    name_note: "Leave it blank to show the search itself.",
    by_size: "&Size",
    by_date: "Date &modified",
    sizes: [
        ("&Any size", ""),
        ("&Empty", "size:0"),
        ("Less than 1 &MB", "size:<1mb"),
        ("More than &10 MB", "size:>10mb"),
        ("More than 1&00 MB", "size:>100mb"),
        ("More than 1 &GB", "size:>1gb"),
        ("More than 10 G&B", "size:>10gb"),
    ],
    dates: [
        ("&Any date", ""),
        ("&Today", "date:today"),
        ("&Yesterday", "date:yesterday"),
        ("Last &7 days", "date:7days"),
        ("Last &30 days", "date:30days"),
        ("This &month", "date:month"),
        ("This y&ear", "date:year"),
    ],
    by_others: "O&ther dates and attributes",
    others: [
        "Date &created",
        "Last &access",
        "Last chan&ge",
        "A&ttributes",
    ],
    created: [
        ("&Any date", ""),
        ("&Today", "created:today"),
        ("&Yesterday", "created:yesterday"),
        ("Last &7 days", "created:7days"),
        ("Last &30 days", "created:30days"),
        ("This &month", "created:month"),
        ("This y&ear", "created:year"),
    ],
    accessed: [
        ("&Any date", ""),
        ("&Today", "accessed:today"),
        ("&Yesterday", "accessed:yesterday"),
        ("Last &7 days", "accessed:7days"),
        ("Last &30 days", "accessed:30days"),
        ("This &month", "accessed:month"),
        ("This y&ear", "accessed:year"),
    ],
    seen: [
        ("&Any date", ""),
        ("Last &10 minutes", "changed:10min"),
        ("Last &hour", "changed:1hour"),
        ("&Today", "changed:today"),
        ("Last &7 days", "changed:7days"),
        ("Last &30 days", "changed:30days"),
        ("&Everything that changed", "changed:!unknown"),
    ],
    attributes: [
        ("&Any attribute", ""),
        ("&Hidden", "attributes:hidden"),
        ("&Read-only", "attributes:readonly"),
        ("&System", "attributes:system"),
        ("&Compressed", "attributes:compressed"),
        ("&Encrypted", "attributes:encrypted"),
        ("&Links", "attributes:reparse"),
    ],
    repeated: ("Dup&licate files", "dupe:name;size"),
    comparing: "Compare &names",
    comparing_title: "Compare names, in this tab and new ones",
    manners: [
        "Match &case",
        "Match &accents",
        "Whole &word",
        "Search the whole &path",
        "&Regular expression",
    ],
    manners_on: [
        "case matters",
        "accents matter",
        "whole word",
        "whole path",
        "regular expression",
    ],
    latest: "R&ecent changes…",
    latest_title: "Recent changes",
    latest_note: "What was created, renamed, moved or deleted on NTFS disks, in the folders you can open.",
    latest_find: "Search in names and folders",
    latest_all: "Include Windows and program folders",
    latest_reading: "Reading the disk journals…",
    latest_none: "No changes.",
    latest_one: "1 change",
    latest_many: "* changes",
    latest_most: "The newest *",
    latest_keys: "Enter shows it in its folder, Ctrl+C copies the path, F5 reads again.",
    latest_renamed: "was *, in #",
    latest_moved: "#, came from *",
    latest_note_here: "What was created, renamed, moved or deleted while the service was running, in the folders you can open.",
    latest_all_here: "Include system and hidden folders",
    latest_reading_here: "Reading the changes…",
    latest_gone: "Neither the item nor its folder is there anymore.",
    latest_events: [
        "Created", "Renamed", "Moved", "Recycled", "Restored", "Deleted",
    ],
    drives: "Disks in the sear&ch…",
    drives_open: "Disks…",
    drives_title: "Disks in the search",
    drives_about: "A disk can leave the search and come back whenever you want.",
    drives_notes: [
        "Everyone who uses this computer shares the same index.",
        "That is why Windows asks for an administrator to change anything here.",
    ],
    drives_put: "Put back",
    drives_again: "Read again",
    drives_asking: "Waiting for Windows to confirm…",
    drives_left: "The disk left everyone's search. Its files stay as they are.",
    drives_back: "The disk returns to the search as soon as it has been read.",
    drives_reading: "Reading every disk again. Until then the search uses the previous index.",
    drives_standing: ["In the search", "Reading…", "Couldn't be read", "Left out"],
    drives_root: "System disk (/)",
    drives_note_here: "That is why the system asks for an administrator's password to change anything here.",
    drives_asking_here: "Waiting for the system to confirm…",
    drives_by_hand: "No password prompt appeared. The command for a terminal was copied.",
    inside: ("Te&xt inside files…", "content:\"\""),
    kinds: [
        "Folder",
        "* document",
        "* picture",
        "* video",
        "* audio",
        "* archive",
        "* program",
        "* code",
        "* file",
    ],

    options: "Op&tions…",
    options_title: "Snout options",
    key_title: "Open Snout from anywhere",
    key_note: if IS_UNIX {
        "With a shortcut, a process of less than 1 MB waits for it."
    } else {
        "With a shortcut, a process of about 1.5 MB waits for it."
    },
    key_none: "No shortcut",
    key_hint: if IS_UNIX {
        "Press the keys together, like Ctrl + Alt + S."
    } else {
        "Click the box and press the keys together, like Ctrl + Alt + S."
    },
    key_ready: "* opens Snout, even when it is closed.",
    key_wrong: "Use a letter, a number, a key from F1 to F24 or the space bar.",
    key_few: if IS_UNIX {
        "* is not enough: hold two of Ctrl, Alt and Shift, or Super."
    } else {
        "* is not enough: hold two of Ctrl, Alt and Shift."
    },
    key_types: "On this keyboard, * types “#”.",
    key_taken: "* is already used by another program.",
    key_menu: "Open from &anywhere…",
    key_asking: "Waiting for the desktop to accept *.",
    key_system: "GNOME keeps this shortcut, and no process waits for it. It also shows up in Settings, under Keyboard.",
    key_unset: "The desktop accepted the request, but the key is chosen in its own settings. Look for Snout among the shortcuts.",
    key_lost: "This desktop does not let a program own a key. In its settings, create a shortcut for the command snout --call.",
    space_bar: "Space",
    without_title: "Folders left out of searches",
    without_open: "Folders left &out…",
    without_pick: "Which folder should be left out?",
    without_go: "Leave out",
    without_note: "They leave the results but stay on the disk as they are.",
    without_none: "No folders left out",
    without_old: "This folder was already left out.",
    without_full: "You already have * folders, and that's the limit.",
    without_far: "This folder is on the network and wasn't in your searches anyway.",
    network_title: "Network folders",
    network_note: "They are read with your permission and only show in your searches.",
    network_none: "No network folders",
    network_new: "Its files join your searches as soon as the reading ends.",
    network_old: "This folder was already on the list.",
    network_near: "This folder is on this computer, so searches already cover it.",
    add: "Add…",
    take: "Remove",
    parts: ["General", "Window", "List", "Search", "Folders", "Outside"],
    parts_list: "Sections",
    window_title: "Window",
    theme: "&Theme",
    themes: [
        if IS_UNIX {
            "Same as the &system"
        } else {
            "Same as &Windows"
        },
        "&Light",
        "&Dark",
    ],
    text_size: "Te&xt size",
    zooms: ["&Larger", "&Smaller", "&Normal"],
    new_window: "New &window",
    windows: "Wi&ndows and tabs",
    tabs_title: "Tabs",
    tabs: [
        "&New tab",
        "&Close tab",
        "&Reopen closed tab",
        "Ne&xt tab",
        "&Previous tab",
    ],
    tastes: [
        "&Suggest while typing",
        "&Icon near the clock",
        "&Closing keeps the window in the icon",
        "Folde&r pane",
        "&Alternating rows",
        "Open with &one click",
        "Double-clicking Folder opens the &folder",
        "Show results only when &searching",
        "Cl&ear the search on close or minimize",
        "&Menu bar (Alt shows it)",
        "&Status bar",
    ],
    hints_title: "Past searches",
    tree_title: "Folders",
    all_folders: "All folders",
    disk: "Local disk",
    more_folders: "and * more folders",
    home_folder: "Home",
    file_system: "File system",
    folder_button: "Folder…",
    no_folder: "N&ot in a folder",
    new_folder: "&New folder",
    new_folder_name: "New folder",
    folder_row: "folder *",
    folder_note: "The folder goes away when its last favorite leaves it.",
    folder_taken: "There is already a folder with that name.",
    folder_undone: "The folder is gone, and its favorites are still here.",
    frame: "&Window",
    list: "L&ist",
    unit: "Size &unit",
    units: ["&Automatic", "&Bytes", "&KB", "&MB"],
    full_screen: "F&ull screen",
    shown_title: "Shown",
    mouse_title: "Mouse",
    idle: "Type to search.",
    icon_title: "Near the clock",
    icon_lost: "This desktop does not show icons of other programs. On GNOME, that needs the AppIndicator extension.",
    outside_title: "In other programs",
    icon_open: "&Open Snout",
    icon_new: "&New window",
    icon_options: "O&ptions…",
    icon_exit: "E&xit",
    shortcuts: "&Keyboard shortcuts…",
    shortcuts_title: "Keyboard shortcuts",
    shortcuts_about: "Every command in the menus can have the key you want.",
    shortcuts_change: "Change…",
    shortcuts_find: "Find a command",
    shortcuts_none: "No command with that name",
    shortcuts_unset: "No shortcut",
    shortcuts_hint: "Click the box and press the keys together.",
    shortcuts_factory: "Originally *.",
    shortcuts_factory_none: "Originally it had no shortcut.",
    shortcuts_also: "* works too.",
    shortcuts_used: "* belongs to “#”. Press it again to move it.",
    shortcuts_lost: "“*” now has no shortcut.",
    shortcuts_plain: "* is for typing. Add Ctrl or Alt.",
    shortcuts_fixed: "* already has a job that can't change.",
    restore: "Restore",
    restore_all: "Restore all",
    restore_ask: "Restore all shortcuts?",
    restore_body: "Every command goes back to its original key, and the ones you chose are lost.",

    help_title: "How to search",
    help_notes: [
        "Type pieces of the name; capitals and accents don't matter. With a space between two terms, both apply.",
        "Click an example to try it. Ctrl+Z then brings back what you had typed.",
    ],
    lessons: [
        Lesson {
            title: "Words in the name",
            examples: &[
                ("photo beach", "has both, in any order"),
                ("photo|beach", "has either one"),
                ("photo !beach", "has photo but not beach"),
                ("\"tax return\"", "has this exact text, space included"),
                ("photo*.jpg", "starts with photo, ends with .jpg"),
            ],
        },
        Lesson {
            title: if IS_UNIX { "Folder" } else { "Folder and disk" },
            examples: &[
                (r"photos\", "everything inside the photos folder"),
                (r"photos\ beach", "beach, inside the photos folder"),
                (r"photos\*.jpg", ".jpg files right in the photos folder"),
                ("c: contract", "contract, only on disk C"),
            ],
        },
        Lesson {
            title: "Type",
            examples: &[
                ("ext:pdf;docx", "only PDF and DOCX files"),
                ("folder: photo", "only folders, with photo in the name"),
                ("file: photo", "only files, with photo in the name"),
                ("repeated:", "same name and size as another"),
            ],
        },
        Lesson {
            title: "Size and date modified",
            examples: &[
                ("size:>1gb", "over 1 GB; use < for under"),
                ("size:1mb..5mb", "from 1 to 5 MB"),
                ("date:today", "today, or yesterday, week, month, year"),
                ("date:7days", "the last 7 days"),
                ("date:2024-06", "June 2024"),
            ],
        },
        Lesson {
            title: "All together",
            examples: &[
                (
                    "beach ext:jpg date:2024 size:>2mb",
                    "JPG photos from 2024, with beach in the name and over 2 MB",
                ),
                (
                    "<contract|receipt> created:2024 content:\"tax return\"",
                    "either one in the name, created in 2024, with tax return in the text",
                ),
            ],
        },
    ],
    help_keys: "Alt+↓ shows your latest searches, and * adds this one to favorites.",
    help_keys_bare: "Alt+↓ shows your latest searches.",
    about_body: if IS_UNIX {
        "Finds files and folders as you type: by name, date or size.\n\nBuilt in Rust to use very little memory. Nothing you search for goes to the internet.\n\nVersion *\nMade by Thomas Solcia"
    } else {
        "Finds files and folders as you type: by name, date, size or the text inside them.\n\nBuilt in Rust to use very little memory. Nothing you search for goes to the internet.\n\nVersion *\nMade by Thomas Solcia"
    },

    item: "item",
    items: "items",
    folder_out: "folder left out",
    folders_out: "folders left out",
    chosen: "* of # items selected",
    open_many: "Open * items?",
    open_many_body: "Each one opens in its own program, all at once.",
    reveal_many: "Open * folders?",
    reveal_many_body: "The items are in different folders, and each one opens in a window.",
    link_many: "Create * shortcuts?",
    link_many_body: "Each selected item gets one on the desktop.",
    link_go: "Create",
    delete_many: "Delete * items?",
    delete_many_body: "They go to the Recycle Bin and take up *.\n\n#",
    and_more: "and * more",
    too_many: "That's too many items",
    too_many_body: "You can use up to * at a time. Select fewer and try again.",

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
    uninstall_body: "The program, its service, the index, your history, favorites and options are deleted. Your files stay as they are.",
    remove: "Remove",
    removing: "Removing…",
    removed: "Snout removed",
    removed_body: "The program, its service and the index were deleted from this computer.",

    service: "Snout (file search)",
    service_body: "Keeps the file index up to date and answers searches from the Snout window.",
};

/// O texto sem a marca da letra de atalho, para usar fora dos menus.
pub fn plain(label: &str) -> String {
    label.replace('&', "")
}

/// Os dois idiomas, para os testes conferirem um e outro.
pub const BOTH: [&Text; 2] = [&PORTUGUESE, &ENGLISH];

#[cfg(windows)]
fn pick(language: u16) -> &'static Text {
    /// Os dez primeiros bits são o idioma. O resto diz de que país.
    const PORTUGUESE_ID: u16 = 0x16;
    if language & 0x3FF == PORTUGUESE_ID {
        &PORTUGUESE
    } else {
        &ENGLISH
    }
}

/// O idioma de um valor como `pt_BR.UTF-8`, que é como o Linux o guarda.
#[cfg(any(unix, test))]
fn pick_named(language: &str) -> &'static Text {
    let is_portuguese = language.split(['_', '.', '@']).next() == Some("pt");
    if is_portuguese { &PORTUGUESE } else { &ENGLISH }
}

#[cfg(windows)]
fn chosen() -> &'static Text {
    // SAFETY: a chamada não recebe nada.
    pick(unsafe { GetUserDefaultUILanguage() })
}

/// A primeira destas variáveis que tiver um valor é a que vale para os textos, como em qualquer programa de lá.
#[cfg(unix)]
fn chosen() -> &'static Text {
    let mut all = ["LC_ALL", "LC_MESSAGES", "LANG"].iter();
    let value = all.find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()));
    pick_named(&value.unwrap_or_default())
}

/// Os textos no idioma em que o sistema aparece para esta pessoa.
pub fn text() -> &'static Text {
    static CHOSEN: OnceLock<&'static Text> = OnceLock::new();
    // Para ver o outro idioma sem mexer no Windows. Não existe na versão final.
    #[cfg(debug_assertions)]
    if std::env::var("SNOUT_IDIOMA").is_ok_and(|v| v == "ingles") {
        return &ENGLISH;
    }
    CHOSEN.get_or_init(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Calendar;
    use crate::how::Manners;
    use crate::local::divide;
    use crate::phrase::terms as split;
    use crate::search::Query;
    use crate::terms::{Same, What};

    #[test]
    fn idioma_do_linux_vem_pelo_nome() {
        for name in ["pt_BR.UTF-8", "pt_PT", "pt", "pt@euro"] {
            assert!(std::ptr::eq(pick_named(name), &PORTUGUESE), "{name}");
        }
        for name in ["en_US.UTF-8", "C.UTF-8", "POSIX", "", "pts_XX"] {
            assert!(std::ptr::eq(pick_named(name), &ENGLISH), "{name}");
        }
    }

    /// Um exemplo que o próprio Snout não entendesse seria pior do que exemplo nenhum.
    #[test]
    fn exemplos_e_linhas_do_menu_sao_entendidos() {
        for t in BOTH {
            let lessons = t.lessons.iter().flat_map(|lesson| lesson.examples);
            let examples: Vec<&str> = lessons.map(|(example, _)| *example).collect();
            let ready = t.sizes.iter().chain(&t.dates).chain([&t.repeated]);
            let ready = ready.map(|(_, term)| *term);
            // As outras formas que as explicações citam.
            let cited: [(&str, &str); 5] = if t.space_bar == PORTUGUESE.space_bar {
                [
                    ("<", "tamanho:<1gb"),
                    ("ontem", "data:ontem"),
                    ("semana", "data:semana"),
                    ("mês", "data:mês"),
                    ("ano", "data:ano"),
                ]
            } else {
                [
                    ("<", "size:<1gb"),
                    ("yesterday", "date:yesterday"),
                    ("week", "date:week"),
                    ("month", "date:month"),
                    ("year", "date:year"),
                ]
            };
            let mut meanings = t.lessons.iter().flat_map(|lesson| lesson.examples);
            for (word, _) in cited {
                assert!(
                    meanings.clone().any(|(_, meaning)| meaning.contains(word)),
                    "{word}"
                );
            }
            assert!(meanings.all(|(_, meaning)| !meaning.is_empty()));
            let cited = cited.map(|(_, term)| term);
            for term in examples.into_iter().chain(cited).chain(ready) {
                let parts = divide(term, Manners::NONE, &Calendar::now(Default::default()));
                assert_eq!(parts.unclear, None, "{term}");
                assert_eq!(Query::parse(&parts.rest).unclear(), None, "{term}");
            }
            for (list, what) in [(t.sizes, What::Size), (t.dates, What::Modified)] {
                assert_eq!(list[0].1, "");
                for (label, term) in &list[1..] {
                    let read = split(term);
                    assert!(read.len() == 1 && read[0].what == Some(what), "{label}");
                }
            }
            let read = split(t.repeated.1);
            assert_eq!(read[0].same(), Some(Same::NAME.with(Same::SIZE)));
        }
    }

    #[cfg(windows)]
    #[test]
    fn portugues_de_qualquer_pais_e_ingles_para_o_resto() {
        for (language, open) in [
            (0x0416, "&Abrir"),
            (0x0816, "&Abrir"),
            (0x0409, "&Open"),
            (0x0C0A, "&Open"),
        ] {
            assert_eq!(pick(language).open, open, "{language:#06x}");
        }
    }
}
