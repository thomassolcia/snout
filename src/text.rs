//! Os textos que a pessoa vê, em português quando o Windows está em português e em inglês nos demais.

use std::sync::OnceLock;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

/// Nos menus, o `&` vem antes da letra que escolhe a linha pelo teclado. O `*` guarda o lugar de um pedaço que muda, e o `#` o de um segundo.
pub struct Text {
    pub hint: &'static str,
    pub offline: &'static str,
    pub busy: &'static str,
    pub nothing: &'static str,
    pub nothing_in: &'static str,
    /// Um termo como `tamanho:` ou `data:` escrito de um jeito que o Snout não conhece.
    pub unclear: &'static str,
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
    pub rename_broken: &'static str,
    pub rename_broken_body: &'static str,
    /// O que o `snout-cli` escreve no terminal.
    pub cli_help: &'static str,
    pub cli_option: &'static str,
    pub cli_value: &'static str,
    pub cli_unclear: &'static str,
    pub cli_failed: &'static str,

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
    pub web_on: &'static str,
    pub web_open: &'static str,
    pub web_port: &'static str,
    pub web_password: &'static str,
    pub web_keep: &'static str,
    pub web_least: &'static str,
    pub web_need: &'static str,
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
    pub exported: &'static str,
    pub exported_many: &'static str,
    pub export_failed: &'static str,
    pub export_lost: &'static str,
    pub export_efu: &'static str,
    pub open_list: &'static str,
    pub open_list_title: &'static str,
    pub list_types: &'static str,
    pub list_failed: &'static str,
    pub list_wrong: &'static str,
    /// O que uma lista guardada diz no lugar do que se diz do computador: na dica do campo, enquanto é lida e no rodapé, com a data dela.
    pub list_hint: &'static str,
    pub list_busy: &'static str,
    pub list_of: &'static str,
    pub select_all: &'static str,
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
    /// Nome, pasta, tamanho, data, extensão e tipo.
    pub orders: [&'static str; 6],
    pub ascending: &'static str,
    pub descending: &'static str,
    /// Nome, pasta, tipo, tamanho e data.
    pub columns: [&'static str; 5],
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
    pub repeated: (&'static str, &'static str),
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
    pub space_bar: &'static str,
    pub without_title: &'static str,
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

    pub help_title: &'static str,
    /// Como se busca e o que fazer com os exemplos.
    pub help_notes: [&'static str; 2],
    /// Dois grupos para cada coluna da tela, e um que junta vários termos.
    pub lessons: [Lesson; 5],
    pub help_keys: &'static str,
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
    nothing_in: "Nada encontrado em *.",
    unclear: "Não entendi “*”. Aperte F1 para ver exemplos.",
    mixed: "Em “*”, os dois lados do | precisam ser termos do mesmo tipo.",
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
    more_columns: "Ma&is colunas…",
    more_title: "Mais colunas",
    more_note: "O que o Windows sabe dizer de cada arquivo. Cada coluna aparece assim que é marcada.",
    more_keys: "Espaço marca e desmarca. O nome à direita serve na busca: prop:System.Author:ana",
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
    rename_broken: "Alguns itens ficaram com o nome novo",
    rename_broken_body: "O Windows não conseguiu mudar o nome de “*”, nem devolver o nome antigo a todos os que já tinham mudado.\n\nCtrl+Z numa janela do Explorer desfaz o que mudou.",
    cli_help: "\
Uso: snout-cli [opções] [busca]

A busca é a mesma da janela: snout-cli ext:pdf \"nota fiscal\" data:hoje
Um texto entre aspas, com espaço no meio, é procurado inteiro.

O que procurar
  -path <pasta>          só dentro desta pasta; um ponto é a pasta de agora
  -filter <tipo>         pasta, documento, imagem, vídeo, áudio, compactado,
                         programa, código ou outro
  /ad  /a-d              só pastas, ou só arquivos
  -search <texto>        a busca inteira num texto só, como na janela
  -all                   também as pastas que as opções deixam de fora
  -filelist <arquivo>    numa lista guardada, e não no computador

Em que ordem e quantos
  -sort <coluna>         name, path, size, date, ext, type ou uma
                         propriedade, como width
  -ascending -descending
  -n <número>            no máximo tantos
  -offset <número>       pula os primeiros

O que mostrar
  -name -folder -ext -type -size -date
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
",
    cli_option: "Não conheço a opção *. Veja as que existem com -help.",
    cli_value: "Falta um valor que sirva para *. Veja um exemplo com -help.",
    cli_unclear: "Não entendi “*”.",
    cli_failed: "Não deu certo: *",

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
    web_line: "&Busca pelo navegador…",
    web_title: "Busca pelo navegador",
    web_on: "Responder a buscas feitas num navegador",
    web_open: "Também a outros aparelhos da rede, com senha",
    web_port: "Porta",
    web_password: "Senha",
    web_keep: "Já há uma senha. Escreva outra só para trocar.",
    web_least: "A senha precisa ter de 8 a 128 letras.",
    web_need: "Escreva uma senha para responder a outros aparelhos.",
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
    exported: "1 item exportado",
    exported_many: "* itens exportados",
    export_failed: "A lista não foi exportada",
    export_lost: "O serviço do Snout parou de responder no meio do caminho. Espere um pouco e tente de novo.",
    export_efu: "Lista de arquivos, para abrir de novo aqui ou no Everything",
    open_list: "Abrir uma l&ista…",
    open_list_title: "Abrir uma lista",
    list_types: "Lista de arquivos",
    list_failed: "A lista não foi aberta",
    list_wrong: "“*” não é uma lista de arquivos do Snout nem do Everything.",
    list_hint: "Buscar em *",
    list_busy: "Lendo a lista…",
    list_of: "Lista guardada em *",
    select_all: "Selecionar &tudo",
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
    ],
    ascending: "&Crescente",
    descending: "Dec&rescente",
    columns: ["&Nome", "&Pasta", "&Tipo", "T&amanho", "&Modificado"],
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
    in_explorer: "“&Pesquisar aqui” no botão direito das pastas",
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
    organize_keys: "F2 muda o nome, Alt+↑ e Alt+↓ mudam a ordem, e Del tira.",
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
    repeated: ("&Arquivos repetidos", "repetidos:"),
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
    key_note: "Com uma combinação, um processo de cerca de 1,5 MB espera por ela.",
    key_none: "Nenhuma combinação",
    key_hint: "Clique no campo e aperte as teclas juntas, como Ctrl + Alt + S.",
    key_ready: "* abre o Snout, mesmo com ele fechado.",
    key_wrong: "Use uma letra, um número, uma tecla de F1 a F24 ou o espaço.",
    key_few: "* é pouco: aperte duas das teclas Ctrl, Alt e Shift.",
    key_types: "Neste teclado, * escreve “#”.",
    key_taken: "* já está com outro programa.",
    space_bar: "Espaço",
    without_title: "Pastas fora da busca",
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
            title: "Pasta e disco",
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
                    "ext:pdf;docx conteúdo:\"nota fiscal\"",
                    "PDF e DOCX com nota fiscal no texto, lidos um a um",
                ),
            ],
        },
    ],
    help_keys: "Alt+↓ mostra as últimas buscas, e Ctrl+D guarda a atual nos favoritos.",
    about_body: "Encontra qualquer arquivo enquanto você digita.\n\nVersão *\nFeito por Thomas Solcia",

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
    nothing_in: "Nothing found in *.",
    unclear: "I don't understand “*”. Press F1 to see examples.",
    mixed: "In “*”, both sides of the | need to be terms of the same kind.",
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
    more_columns: "Mo&re columns…",
    more_title: "More columns",
    more_note: "What Windows can tell about each file. A column shows up as soon as you check it.",
    more_keys: "Space checks and unchecks. Search by the name on the right: prop:System.Author:ana",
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
    rename_broken: "Some items were left with the new name",
    rename_broken_body: "Windows couldn't rename “*”, nor give their old names back to all the ones already renamed.\n\nCtrl+Z in an Explorer window undoes the changes.",
    cli_help: "\
Usage: snout-cli [options] [search]

The search is the same as in the window: snout-cli ext:pdf \"tax return\"
date:today
Quoted text with a space in it is searched for as a whole.

What to look for
  -path <folder>         only inside this folder; a dot is the current one
  -filter <type>         folder, document, picture, video, audio, archive,
                         program, code or other
  /ad  /a-d              only folders, or only files
  -search <text>         the whole search as one text, as in the window
  -all                   also the folders left out in the options
  -filelist <file>       in a saved list, not on this computer

In what order and how many
  -sort <column>         name, path, size, date, ext, type or a property,
                         such as width
  -ascending -descending
  -n <number>            at most this many
  -offset <number>       skips the first ones

What to show
  -name -folder -ext -type -size -date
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
",
    cli_option: "I don't know the option *. See the ones there are with -help.",
    cli_value: "* needs a value that makes sense. See an example with -help.",
    cli_unclear: "I don't understand “*”.",
    cli_failed: "It didn't work: *",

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
    web_on: "Answer searches made in a browser",
    web_open: "Also from other devices on the network, with a password",
    web_port: "Port",
    web_password: "Password",
    web_keep: "There is a password already. Write another only to change it.",
    web_least: "The password needs 8 to 128 letters.",
    web_need: "Write a password to answer other devices.",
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
    exported: "1 item exported",
    exported_many: "* items exported",
    export_failed: "The list was not exported",
    export_lost: "The Snout service stopped answering along the way. Wait a moment and try again.",
    export_efu: "File list, to open again here or in Everything",
    open_list: "Open a &list…",
    open_list_title: "Open a list",
    list_types: "File list",
    list_failed: "The list was not opened",
    list_wrong: "“*” is not a file list from Snout or Everything.",
    list_hint: "Search in *",
    list_busy: "Reading the list…",
    list_of: "List saved on *",
    select_all: "Select &all",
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
    ],
    ascending: "&Ascending",
    descending: "&Descending",
    columns: ["&Name", "&Folder", "&Type", "&Size", "&Modified"],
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
    in_explorer: "“&Search here” when right-clicking folders",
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
    organize_keys: "F2 renames, Alt+↑ and Alt+↓ change the order, and Del removes.",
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
    repeated: ("Dup&licate files", "dupe:name;size"),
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
    key_note: "With a shortcut, a process of about 1.5 MB waits for it.",
    key_none: "No shortcut",
    key_hint: "Click the box and press the keys together, like Ctrl + Alt + S.",
    key_ready: "* opens Snout, even when it is closed.",
    key_wrong: "Use a letter, a number, a key from F1 to F24 or the space bar.",
    key_few: "* is not enough: hold two of Ctrl, Alt and Shift.",
    key_types: "On this keyboard, * types “#”.",
    key_taken: "* is already used by another program.",
    space_bar: "Space",
    without_title: "Folders left out of searches",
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
            title: "Folder and disk",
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
                    "ext:pdf;docx content:\"tax return\"",
                    "PDF and DOCX with tax return in the text, read one by one",
                ),
            ],
        },
    ],
    help_keys: "Alt+↓ shows your latest searches, and Ctrl+D adds this one to favorites.",
    about_body: "Finds any file as you type.\n\nVersion *\nMade by Thomas Solcia",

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
    use crate::calendar::Calendar;
    use crate::local::divide;
    use crate::search::Query;
    use crate::terms::{Same, What, repeated, split};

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
                let parts = divide(term, &Calendar::now(Default::default()));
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
            assert_eq!(repeated(&read[0].value()), Some(Same::NameAndSize));
        }
    }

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
