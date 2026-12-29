<img src="assets/snout.png" width="128" alt="A logo do Snout, um focinho de gato âmbar com as bochechas claras">

# Snout

Busca instantânea de arquivos no Windows, escrita do zero em Rust. A ideia é ter o que o Everything faz de melhor, que é achar qualquer arquivo enquanto se digita, gastando o mínimo de memória possível e com a minha cara.

![A janela do Snout procurando por "vi" numa pasta de demonstração](docs/janela.png)

O nome é focinho em inglês: ele fareja o arquivo e aponta onde está.

## Como funciona

São dois programas principais. O `snout-service.exe` roda como serviço, mantém o índice dos discos em dia e responde às buscas. O `snout.exe` é a janela: pergunta tudo ao serviço e não precisa de administrador. Ela abre já com a lista em cerca de 50 ms, então não precisa ficar escondida esperando. Quem quiser pode escolher uma [combinação de teclas](#opções) para abri-la de qualquer lugar, ou um [ícone perto do relógio](#ícone-perto-do-relógio). A primeira vez demora mais, e logo depois de instalar chegou a 580 ms. Fechar a última janela encerra o processo.

### O índice

O NTFS guarda uma entrada por arquivo numa tabela única, a MFT. Ler essa tabela direto do volume é muito mais rápido do que abrir pasta por pasta, e é isso que permite indexar um disco inteiro em cerca de um segundo. Depois da primeira leitura, o motor acompanha o USN Journal, o diário em que o Windows anota cada mudança, e só lê tudo de novo se o diário tiver descartado alguma coisa.

O índice foi desenhado em volta da memória:

- Cada nome é guardado uma vez só, em ordem alfabética e sem repetir o começo que ele tem em comum com o anterior. Neste computador há menos nomes diferentes do que metade dos itens, então isso também deixa a busca mais curta.
- Os itens ficam na ordem dos nomes. A posição de um item já é a ordem alfabética dele, sem lista à parte.
- Pasta, tamanho e datas usam só os bits necessários. Os poucos valores grandes demais vão para uma lista separada em vez de alargar a coluna toda. Os atributos se repetem tanto que cada combinação é guardada uma vez, e o item leva só o número dela.
- O arquivo de índice é mapeado, não carregado. Se outro programa precisar de memória, o Windows descarta essas páginas e lê de novo quando fizer falta.

O arquivo de índice não é alterado. O que muda depois fica numa lista pequena em memória, e de tempos em tempos tudo é gravado num índice novo.

Pendrives e HDs em FAT32 ou exFAT não têm nem a tabela nem o diário, e um disco em ReFS não tem a tabela. Neles só resta abrir pasta por pasta. O serviço relê um disco desses enquanto houver uma janela aberta, no máximo a cada 15 segundos, ou logo em seguida se o espaço livre mudou ou se foi o próprio Snout que mexeu num arquivo, e acerta no índice só o que está diferente. Uma leitura demorada descansa mais, para não ocupar o disco. Com a janela fechada ou minimizada ninguém relê nada.

Um disco que chega é lido à parte e somado ao índice pronto, e um que sai é retirado dele, sem reler os outros. Aqui um exFAT com 20 mil arquivos apareceu na busca 1,3 segundo depois de encaixado, e sumiu em menos de um depois de sair. Um pendrive ejetado e ainda encaixado é um caso à parte: ele mantém a letra, e o Windows continua respondendo por ele de memória. Por isso o serviço também pergunta ao aparelho, a cada 2 segundos com a janela aberta, se ainda há mídia nele. Se há vários itens selecionados nessa hora, a troca espera até dois minutos, para quem escolheu os arquivos e só então encaixou o pendrive não perder a seleção.

Uma linha do diário nunca é aplicada pelo que ela diz: o motor pergunta ao NTFS como o arquivo está naquele momento. Fica mais simples do que simular cada renomeação, e reler uma linha não causa problema.

### O serviço e a janela

Os dois conversam por um pipe com nome. Quem guarda o resultado da busca é o serviço, e a janela pede só o pedaço da lista que está na tela. Por isso ela gasta a mesma coisa com dez ou com setecentos mil achados.

Ler um volume direto exige privilégio, e o serviço roda como SYSTEM. Isso pesou em algumas decisões:

- O executável fica em Arquivos de Programas e o índice numa pasta ao lado, fechada para usuários comuns.
- O serviço abre mão dos privilégios que não usa.
- Qualquer usuário do computador pode perguntar, mas só o sistema e administradores podem abrir a outra ponta do canal. Assim um programa comum não se passa pelo serviço. O canal não aceita conexão de outra máquina.
- As [pastas de rede](#opções) quem lê é a janela, com a permissão de quem a abriu, e o serviço só mostra cada uma para essa pessoa. Quem diz quem está do outro lado do canal é o Windows, não a janela.
- Cada volume é aberto só na hora da consulta. Com ele aberto o tempo todo, o Windows não deixaria remover um HD externo com segurança.

A janela usa os controles do próprio Windows, sem navegador embutido nem biblioteca de interface.

### Filtros, ordens e menus

A barra abaixo da busca mostra só um tipo de item: pastas, documentos, imagens, vídeos, áudio, compactados, programas ou código. O tipo sai da extensão, e a lista de extensões fica em `src/kind.rs`. A lista pode ser ordenada por nome, pasta, tipo, extensão, tamanho, atributos ou por qualquer uma das quatro datas, pelo título da coluna ou pelo menu. Cada coluna fora o nome pode ser escondida, e as de criação, último acesso, última mudança e atributos começam assim.

O rodapé soma o tamanho do que a busca achou. Se uma pasta e um arquivo de dentro dela aparecem juntos, o arquivo conta uma vez só. É a soma dos tamanhos, e não o espaço no disco: um arquivo do OneDrive que ainda não foi baixado entra com o tamanho inteiro.

![O menu do botão direito em cima de um arquivo](docs/janela-menu.png)

O botão direito traz as ações do dia a dia. Renomear acontece na própria lista, e excluir manda para a Lixeira pelo Explorer, com o Ctrl+Z e os avisos de sempre. O menu completo do Explorer, com o que os outros programas penduram nele, fica em "Mais opções do Windows". Ele só é montado quando alguém o abre, porque carrega partes desses programas para dentro da janela.

Dentro de um campo de texto o menu também é o do Snout: desfazer, recortar, copiar, colar, apagar e selecionar tudo. O do Windows trazia ainda os caracteres de controle Unicode e o sentido da leitura, que saíram. Colar um texto com esses caracteres continua funcionando.

"Copiar para" e "Mover para" perguntam a pasta e levam os itens até ela, um ou vários, de qualquer lugar. Quem pergunta e quem copia é um processo à parte, que abre nessa hora e some quando termina. Dentro da janela, a cópia deixava quase 3 MB que só saíam ao fechar. Assim também dá para fechar o Snout no meio de uma cópia grande. O andamento e as perguntas sobre nomes repetidos são os do Explorer.

"Mudar as datas…", no menu Arquivo, troca quando um item foi modificado, criado e aberto pela última vez, em um ou em vários de uma vez. O que ficar em branco não muda. Fica fora do botão direito de propósito: é raro, e o Ctrl+Z do Explorer não desfaz, como a própria tela avisa.

"Copiar outros dados" leva para a área de transferência a pasta de cada item, uma vez só mesmo que vários estejam nela, o nome sem a extensão ou a linha inteira, com o título das colunas, pronta para colar numa planilha. "Abrir o terminal aqui" abre o Terminal do Windows na pasta do item, ou o PowerShell se ele não estiver instalado. Os dois são chamados pelo caminho inteiro, porque só com o nome o Windows procura primeiro na pasta aberta, e um programa que alguém deixou lá rodaria no lugar deles.

"Criar atalho na área de trabalho" põe lá um atalho para cada item selecionado, com o nome que o Explorer daria. O rodapé avisa quando eles ficam prontos, porque a área de trabalho costuma estar atrás das janelas, e com mais de 15 itens o Snout pergunta antes. Eles também saem do processo à parte: feito dentro da janela, um atalho só já deixava 1,5 MB nela.

A janela lembra tamanho, posição, colunas, ordem e se estava em lista ou em grade. O filtro não: abrir já escondendo arquivos seria um jeito fácil de achar que alguma coisa sumiu.

### Curingas, extensões, "ou" e "não"

![Contratos, notas e recibos, sem os arquivos do Word](docs/janela-curingas.png)

`*.jpg`, `ext:pdf;docx`, `foto|vídeo` e `!backup` seguem o Everything, para quem vem dele não reaprender nada. O `|` junta antes do espaço: `praia foto|vídeo` pede praia, e mais uma das outras duas. Com `*` ou `?` o termo passa a ser o nome inteiro, porque sem isso `*.jpg` acharia também `praia.jpg.txt`.

O `*` não atravessa pastas. `fotos\*.jpg` acha o que está direto em `fotos`, e `fotos\ *.jpg`, com o espaço, também o que está mais fundo. O `**` atravessa: `c:\projetos\**\notas.txt` acha esse arquivo em qualquer nível. O `!` só vale no começo da palavra, então `oi!` continua sendo um nome, e entre aspas ele é uma letra como as outras.

Num ponto o Snout é diferente de propósito. Quem escreve `foto|` ou `foto !` ainda está no meio da frase, e até a palavra seguinte chegar a lista continua mostrando `foto`. O Everything mostraria tudo num caso e nada no outro.

### Como um termo é comparado

Maiúsculas e acentos não fazem diferença, e um termo pode estar em qualquer pedaço do nome. Uma palavra com `:` na frente muda isso só para ele: `maiusculas:Foto`, `acentos:avó`, `palavra:rio`, que não acha `horário`, ou `comeca:` e `termina:`. Elas se juntam, como em `arquivo:maiusculas:Foto`, e valem para um grupo inteiro em `maiusculas:<Foto Praia>`. Com `no` ou `sem` na frente, desligam. São as mesmas do Everything, também com o nome em português.

O submenu "Comparar os nomes", em Pesquisar, liga as cinco mais comuns para a busca inteira, quase todas com as teclas do Everything. O que está ligado é da aba, como o filtro: uma pode ler o campo como expressão enquanto a do lado diferencia maiúsculas, e cada uma continua como estava ao trocar de aba ou ao reabrir uma fechada. Uma aba ou uma janela nova começa como a que estava na frente, e o Snout aberto outra vez, como a última que fechou. Um jeito de comparar esquecido ligado esconderia arquivos sem dizer por quê, então o rodapé mostra os que estão valendo.

Uma busca que já vem pronta não herda nada disso. Um favorito guarda no próprio texto o que estava ligado, e um exemplo da ajuda ou uma busca aberta de fora acham sempre a mesma coisa. Quem escolhe uma pasta no painel com o campo lido como expressão também não a perde: ela passa a estar escrita, com `regex:` e aspas, e a pasta entra ao lado.

### Expressões regulares

`regex:^img_\d+\.jpg$` ou `expressao:` procura por uma expressão, que vai até o próximo espaço. O `|` e os parênteses são dela, e aspas deixam pôr um espaço no meio. Sem mais nada ela não diferencia maiúsculas nem acentos, como o resto da busca, e vale para um pedaço do nome: para o nome inteiro, `^` no começo e `$` no fim. Com `\\` ou `:` dentro, ela olha o caminho inteiro, como em `regex:^c:\\users\\.*\.log$`.

O motor é do próprio Snout. As bibliotecas comuns tentam um caminho de cada vez e voltam atrás quando ele não dá certo, e uma expressão curta como `(a+)+b` pode levar anos num nome comprido. O serviço atende qualquer usuário do computador com a conta do sistema, então isso seria um jeito fácil de travá-lo. Aqui todos os caminhos são seguidos ao mesmo tempo e cada letra é lida uma vez: na lista inteira, uma expressão sobre o nome leva de 3 a 8 ms, e uma sobre o caminho, de 19 a 36. O preço é não haver referência para trás (`\1`) nem olhar em volta (`(?=`), que não cabem nesse jeito de procurar. Uma expressão feita para gastar demais não acha nada.

### Pelo lugar e pelo que há dentro

`contém:*.rs` acha as pastas que têm um arquivo desses, `vazia:` as que não têm nada, `quantositens:>1000` as cheias demais, `dentro:c:\fotos` só o que está direto numa pasta e `comprimento-do-caminho:>259` os caminhos que muitos programas não conseguem abrir. Nada disso fica guardado no índice. Quando uma busca pede, o serviço dá uma volta pelas pastas, conta e joga fora no fim, o que leva de 4 a 16 ms na lista inteira. Guardar as contas prontas custaria memória o tempo todo por uma pergunta que quase nunca é feita.

A mesma volta responde sobre o que há em volta de qualquer item. `irmão:package.json` acha o que tem um desses ao lado, `descendente:*.psd` as pastas que têm um em qualquer nível, `pai:<data:hoje>` o que está numa pasta mexida hoje e `ancestral:<…>` o mesmo com todas as de cima. Outra palavra pode vir grudada para dizer o que olhar no parente, e é assim que `parent-size:`, `child-dm:`, `ancestor-name:` e as outras do Everything valem aqui, sem uma lista de cada uma: `pai-tamanho:>1gb` é o mesmo que `pai:<tamanho:>1gb>`.

`imagem:`, `vídeo:`, `documento:` e as outras são os filtros da barra escritos no texto, e por isso cabem num favorito, num grupo ou depois de um `!`. A lista completa, com os nomes em inglês do Everything, está em [docs/busca.md](docs/busca.md), e um teste confere que ela não esqueceu nenhuma palavra.

### Arquivos repetidos

![Os arquivos da pasta de demonstração que têm uma cópia em outra pasta](docs/janela-repetidos.png)

`repetidos:` deixa na lista só os arquivos que têm outro com o mesmo nome e o mesmo tamanho. Ele vale dentro do resto da busca: `repetidos: ext:jpg` compara só as fotos, e `repetidos: downloads\` só o que está em Downloads. O menu Pesquisar liga e desliga o termo. Com `repetidos:nome` basta o nome ser igual, e dá para escolher outras coisas: `repetidos:tamanho;ext` acha cópias que mudaram de nome. Só pelo tamanho também vale, mas quase todo arquivo pequeno tem outro do mesmo tamanho. O `dupe:` do Everything e as variações dele funcionam e, como lá, sozinho ele olha só o nome.

`únicos:` é o contrário, os que não têm outro igual, e `distintos:` deixa um de cada. Junto de `repetidos:`, `cópias:>2` pede os grupos com mais de dois iguais, `cópia-em:d:\backup` os que têm um dos iguais ali e `porgrupo:1` mostra só um de cada grupo. Um arquivo só é comparado com o que o resto da busca acha, então as duas pastas precisam estar nela: `<downloads\|d:\backup\> cópia-em:d:\backup`.

O Snout compara nome e tamanho e não abre os arquivos, então dois repetidos quase sempre são cópias, mas isso não é garantia. Vale olhar antes de apagar.

### Tamanho e data

![A lista só com os arquivos de mais de 50 MB da pasta de demonstração](docs/janela-tamanho.png)

`tamanho:>1gb` e `data:hoje` são termos como os outros: dá para juntar com pedaços do nome, com um disco ou com um filtro. O menu Pesquisar traz os mais comuns prontos e escreve o termo no campo, em vez de guardar um filtro escondido. O que está limitando a lista fica à vista, e apagar o texto desfaz.

As palavras valem em português e em inglês, com o Windows em qualquer idioma, e são as mesmas do Everything onde ele já tem uma. O dia e o mês são lidos na ordem em que a pessoa os vê na lista. Como o serviço roda em outra conta e não sabe qual é, a janela manda isso junto com a busca. Quando o dia vira, uma lista que fala de datas é refeita, mesmo com o disco parado. Uma que conta horas ou minutos se refaz a cada 10 segundos.

São quatro datas: `data:` é a de modificação, `criação:` a de criação, `acesso:` a do último acesso e `mudou:` a de quando o Snout viu o item ser criado, renomeado, movido ou alterado. Um dia pode levar a hora junto, como em `data:2026-12-28T14:30` ou `data:9:00..10:30`, e `mudou:2horas` conta de agora para trás. `7dias` são dias inteiros, com o de hoje, e `last7days` conta até o segundo, como no Everything. O submenu "Outras datas e atributos", em Pesquisar, traz as mais comuns.

A do último acesso merece desconfiança. O Windows a desliga em muitos computadores e, onde ela vale, o NTFS só a grava se a anterior tiver mais de uma hora. Ele também não anota no diário que um arquivo foi lido, então o índice fica com a data que viu na última vez em que o arquivo mudou ou em que o disco foi lido inteiro.

`atributos:oculto` ou `atributos:h` acha pelos atributos do arquivo, com as letras que o Explorer mostra. Eles também são uma coluna.

Um valor sozinho vale o arredondado: `tamanho:10mb` acha de 9,5 a 10,5 MB. Se o termo não fizer sentido, a lista fica vazia e diz qual foi. Ignorar o erro mostraria arquivos que a pessoa pediu para não ver.

O tamanho de uma pasta é a soma do que há nela, então `tamanho:>1gb` traz também as pastas grandes. `arquivo:` deixa só os arquivos.

### Mudanças recentes

Ctrl+J, ou o fim do menu Pesquisar, abre uma lista do que foi criado, renomeado, movido, mandado para a Lixeira ou apagado, do mais novo para o mais antigo. O campo procura no nome e na pasta, de agora e de antes, e `!palavra` tira o que tiver a palavra. Enter mostra o item na pasta dele ou, se ele não existe mais, só a pasta.

O Snout não guarda esse passado. O NTFS já o anota no diário, e o serviço lê os últimos 16 MB de cada um na hora em que alguém abre a lista, o que leva uns 70 ms aqui e não deixa nada na memória. Quanto tempo isso cobre depende do movimento do disco, e uma compilação grande enche tudo em pouco tempo. Discos sem diário e pastas de rede ficam de fora.

O diário anota muito mais do que interessa. Um arquivo que durou menos de um minuto não aparece, nem a troca que os programas fazem ao salvar, gravando ao lado e pondo o novo no lugar do original. As pastas do Windows e dos programas, com o AppData, só entram marcando a caixa.

Um arquivo apagado não tem mais permissões que digam quem podia vê-lo, então quem responde por ele é a pasta em que estava. Só aparece o que aconteceu numa pasta que ainda existe e que o Windows deixa aquela pessoa abrir. De um arquivo que saiu de uma pasta aberta para uma fechada, ela só fica sabendo que ele não está mais lá.

### Texto dentro dos arquivos

`conteúdo:"nota fiscal"` procura o texto dentro dos arquivos, e o comando fica no menu Pesquisar. Ele não tem índice: cada arquivo que o resto da busca achou é aberto e lido na hora, então `ext:pdf;docx conteúdo:"nota fiscal"` termina muito antes do que o termo sozinho. O rodapé mostra quantos já foram lidos, os achados entram na lista conforme aparecem, e mudar o texto interrompe a leitura. Maiúsculas e acentos não fazem diferença, a não ser que a busca peça: os [jeitos de comparar](#como-um-termo-é-comparado) e as expressões regulares valem também aqui, com `^` e `$` no começo e no fim de cada linha.

Um termo desses pode estar num grupo ou depois de um `!`, e o `|` junta dois deles. O que não tem resposta é misturar os dois lados num ponto em que nenhum responde sozinho, como em `foto|conteúdo:multa`: o serviço sabe quais têm foto no nome, a janela só leria os que ele achou, e os outros ficariam de fora sem ninguém saber. Nesses casos a lista fica vazia e diz por quê. As combinações que valem estão em [docs/busca.md](docs/busca.md#o-que-há-dentro-dos-arquivos).

O serviço nunca abre um arquivo, porque ele roda como SYSTEM e mostraria a uma pessoa o que é de outra. Quem lê é um processo à parte com a permissão de quem buscou, que termina junto com a leitura. Assim a janela fica nos mesmos 4,5 MB depois de uma busca dessas. Ele conta à janela só as posições que ficam, e ela as repassa ao serviço, que trata o resultado como qualquer outra lista.

Texto puro é reconhecido em UTF-8, UTF-16 e na codificação antiga do Windows. Documentos do Word, do Excel, do PowerPoint e do LibreOffice são abertos pelo próprio Snout. PDF, RTF, e-mails e os formatos antigos do Office passam pelos leitores que o Windows tem instalados, os mesmos da pesquisa do Explorer. Como alguns vêm de outros programas, eles trabalham num segundo processo, sem permissão de gravar nem de abrir outro programa e com limite de tempo e de memória. Um leitor que trava perde só aquele arquivo, e o rodapé diz quantos não puderam ser lidos. O que está só na nuvem não é baixado.

### O que o arquivo diz de si

`largura:>1920`, `duração:>10min`, `artista:caetano`, `câmera:canon` e `tirada:2024` olham o que há gravado dentro de fotos, músicas, vídeos e documentos, e `sha256:` acha o arquivo que tem aquela soma. Os nomes mais comuns têm uma palavra própria nos dois idiomas, e `prop:System.Author:ana` alcança qualquer outro que o Windows conheça. "Mais colunas…", no fim do menu das colunas, põe qualquer um deles na lista, menos o que já é uma coluna de sempre, como a data de criação. Clicar no título da coluna nova ordena por ela, e quem não tem a propriedade fica no fim nos dois sentidos.

O índice não guarda nada disso, porque multiplicaria a memória para servir a poucos arquivos. Os valores são lidos na hora, com o sistema de propriedades do Windows, só para as linhas que estão na tela ou para o que o resto da busca já achou. Os leitores são os mesmos do Explorer, alguns instalados por outros programas, então quem os usa é o mesmo processo preso da busca no conteúdo. Ele termina três segundos depois de a lista parar de rolar, e a janela guarda só o texto das últimas 600 linhas. Sem nenhuma coluna dessas, nada disso existe.

As somas CRC-32, MD5, SHA-1 e SHA-256 precisam ler o arquivo inteiro. Por isso só são calculadas quando a coluna está na lista ou quando a busca pede, e numa busca ficam por último, depois de tudo o que decide mais depressa. As contas são as do próprio Windows, fora o CRC-32, que ele não oferece.

### Ver sem abrir

![O painel ao lado da lista, com a foto selecionada](docs/janela-painel.png)

Ctrl+Shift+P, ou o menu Exibir, abre um painel ao lado da lista com o arquivo selecionado: fotos, um quadro do vídeo, o começo de um texto ou de um código e as páginas de um PDF, que passam com a roda do mouse. A borda do painel muda a largura dele. O texto pode ser marcado e copiado, e só os primeiros 64 KB aparecem.

As imagens vêm do mesmo lugar das miniaturas. O PDF usa o leitor que já vem no Windows, num processo que desenha uma página e termina, porque dentro da janela ele deixaria uns 75 MB para trás. Com o painel aberto a janela fica entre 5 e 7 MB. O que o Windows não sabe desenhar aparece com o ícone e os dados do arquivo, e um documento do Word só tem visualização com o Office instalado. Um arquivo que está só na nuvem não é baixado para isso.

### Painel de pastas

Ctrl+B, ou o menu Exibir, abre à esquerda a árvore dos discos e das pastas de rede. Escolher uma pasta escreve o caminho dela no campo, com uma barra no fim, e a busca passa a valer só ali dentro. O que já estava escrito continua, e a pasta seguinte entra no lugar da anterior. "Todas as pastas", na primeira linha, tira o limite. O caminho também funciona no outro sentido: quem o digita, cola ou abre num favorito vê a árvore se abrir até a pasta.

As setas andam pelas pastas, Enter passa para a lista, e começar a digitar volta para o campo. Um nível só é lido quando se abre, e é esquecido quando se fecha, então abrir de novo mostra o que há no disco naquela hora. Quem lê é a própria janela, com as permissões de quem está usando, e um disco lento não a deixa parada. As pastas que o Windows esconde de todos e as que só apontam para outro lugar ficam de fora. Numa janela estreita demais para a árvore, a lista e a visualização, quem sai é a árvore, e o limite continua escrito no campo.

O controle é o do Windows, criado quando o painel abre e desfeito quando fecha. Com a árvore aberta até uma pasta de dentro do Windows, a janela foi de 4,4 para 4,6 MB.

### Exportar a lista

Ctrl+S guarda o que a busca achou num arquivo: uma planilha CSV, com tudo o que as colunas mostram, até as escondidas, ou um texto com um caminho por linha. Com vários itens selecionados vão só eles. Quem escreve é um processo à parte, em pedaços, então dá para continuar buscando: a lista inteira daqui, com 755 mil itens, deu 113 MB e levou uns 9 segundos na versão de desenvolvimento.

A planilha leva também as colunas de "Mais colunas" que estiverem na tela, com o que a janela mostra em cada uma e as datas no formato da coluna de sempre. Para isso cada arquivo precisa ser aberto, então o rodapé conta quantos já foram e Arquivo › Parar a exportação larga no meio, sem deixar nada para trás nem mexer no arquivo que já existia. O processo à parte guarda antes a lista num temporário, porque o serviço não ficaria com ela por tanto tempo. Fechar a janela não interrompe nada. No texto com um caminho por linha e na lista do Everything elas não têm lugar.

### Listas guardadas

Ctrl+S também guarda a lista como um arquivo `.efu`, o formato de listas do Everything, e Ctrl+O abre um deles, feito aqui ou lá. Serve para saber o que há num HD externo que está na gaveta, ou para comparar uma pasta com o que ela era no mês passado.

A lista abre numa janela só dela, com o nome do arquivo no título e no campo de busca e a data em que foi guardada no rodapé, para não ser confundida com o disco. Ali funcionam a busca, os filtros, as ordens e a seleção de sempre, e nada muda sozinho: o que for renomeado ou apagado continua aparecendo como estava. A criação e os atributos vêm junto, então `criação:2024` e `atributos:oculto` também respondem. As pastas fora da busca e as de rede não valem para ela, e o que fala do computador inteiro fica apagado nos menus dessa janela: Opções, Mudanças recentes, Discos na busca, a busca pelo navegador e o painel de pastas.

Quem lê o arquivo e responde às buscas é o `snout-cli`, chamado por essa janela, com o mesmo motor do serviço e um canal em que só a pessoa entra. O serviço não abre arquivo de ninguém, e a memória da lista vai embora quando a janela fecha.

### Pelo navegador

"Busca pelo navegador", em Opções ou em Arquivo > Fora da janela, faz o Snout responder também em `http://127.0.0.1:8321/`, com a mesma busca, os filtros e a ordem por coluna. Vem desligada. Serve para procurar um arquivo do computador pelo celular, ou para outro programa fazer perguntas: com `&json=1` no endereço a resposta vem em JSON, com os nomes que o servidor do Everything usa (`search`, `offset`, `count`, `sort`, `ascending`, e `case`, `diacritics`, `wholeword`, `path` e `regex` para o jeito de comparar).

Só saem nomes, pastas, tamanhos e datas. As mudanças recentes e os discos não têm página. Não há como baixar nada, e as buscas que dependem de abrir os arquivos, como `conteúdo:`, são recusadas, porque dizer quais têm uma palavra já seria contar o que há neles. As páginas não têm nenhum programa dentro.

De fábrica só este computador é atendido, e uma página da internet aberta no mesmo navegador não consegue ler a lista. As outras contas dele conseguem, porque sem senha não há como saber quem pergunta. Por isso, sem senha a resposta nunca traz as pastas de rede, que são só de quem as pôs na busca. Com a senha elas aparecem, para quem a souber. Para atender os outros aparelhos da rede é obrigatório criar uma senha, e o firewall do Windows pergunta uma vez se pode. No registro fica só o resultado de uma conta demorada feita com ela, de onde a senha não volta, e uma senha errada custa um segundo a quem tenta. A conexão não é cifrada: numa rede de outras pessoas alguém poderia ver a senha passar, então isto é para a rede de casa.

Quem atende é um processo na conta da pessoa, de 1,8 MB na versão de desenvolvimento, que só existe com a opção ligada. O serviço, que roda como SYSTEM, não chega perto da rede.

### Histórico

![As últimas buscas, abertas embaixo da seta do campo](docs/janela-historico.png)

A seta no fim do campo, Alt+↓ e o menu Pesquisar mostram as últimas 20 buscas. Escolher uma escreve o texto no campo, e Ctrl+Z traz de volta o que estava lá.

Quando a digitação para um instante, as buscas guardadas que continuam o que está escrito aparecem embaixo do campo. As setas escolhem uma, Enter ou Tab a escrevem, e Esc as dispensa até o campo ser esvaziado. Sem nenhuma escolhida, o Enter abre o primeiro resultado como sempre, e quem digita sem parar nem chega a vê-las. Dá para desligar em Opções ou no menu do histórico.

A lista muda a cada letra, então guardar todo texto encheria o histórico de pedaços de palavra. Entra a busca que levou a abrir, copiar ou mexer em algum item, e a que ficou dois segundos na tela com resultados. Esta segunda só é guardada quando a pessoa passa para outra busca ou fecha a janela, porque uma pausa no meio da palavra também dura dois segundos. Uma busca repetida volta para o começo da lista em vez de aparecer duas vezes.

Só o texto é guardado, sem o filtro da barra nem o que estiver ligado em "Comparar os nomes". Ele fica no registro do Windows, em `HKCU\Software\Snout`, na conta de quem buscou e sem criptografia. No mesmo menu dá para limpar tudo ou parar de guardar, e parar não apaga o que já estava lá. Desinstalar apaga o histórico de quem desinstalou.

### O que já foi aberto

O Snout conta quantas vezes cada item foi aberto por ele, e quando foi a última. "Aberturas" e "Aberto em" ficam em "Mais colunas…", e clicar no título de uma delas traz para cima o que mais se usa. Na busca, `aberturas:>3` e `aberto:hoje`. Só conta o que foi aberto pelo Snout, porque o que se abre pelo Explorer ou por outro programa ele não vê.

A conta fica no registro de cada pessoa, e não no índice, que é do computador inteiro. Ela guarda até 5 mil itens e, quando enche, solta os que ficaram mais tempo sem abrir. Renomear pelo Snout leva a conta junto. No menu Pesquisar, em Histórico, dá para zerar ou parar de contar, e desinstalar apaga tudo.

### Favoritos

![O menu dos favoritos aberto, com a busca atual marcada e a estrela cheia no campo](docs/janela-favoritos.png)

A estrela do campo, Ctrl+D ou o menu Favoritos guardam a busca atual, e o mesmo gesto tira. Estrela cheia quer dizer que ela já está guardada. Diferente do histórico, o filtro da barra vai junto: "praia" em Imagens e "praia" em Tudo são dois favoritos, e dá para guardar só um filtro.

![A tela de organizar, com um favorito que ganhou nome e o campo para trocá-lo](docs/janela-organizar.png)

"Organizar favoritos", no mesmo menu ou com Ctrl+Shift+D, dá um nome a cada um e muda a ordem. Sem nome, o menu mostra a própria busca. Tudo vale na hora, sem botão de confirmar, e o nome é guardado enquanto se escreve. Quem tira um favorito sem querer e o guarda de novo em seguida recebe de volta o nome e o lugar que ele tinha.

O botão "Pasta…" da mesma tela põe o favorito numa pasta, que vira um submenu no menu Favoritos. A pasta existe enquanto houver algum favorito nela. Mudar o nome dela, subir ou descer vale para todos de uma vez, e tirá-la só solta os favoritos. Uma versão do Snout de antes das pastas não mostra os que estão numa, mas também não os apaga.

Nada sai dessa lista sozinho. São até 30, e com ela cheia o Snout avisa em vez de esquecer o mais antigo. Se o registro não puder ser lido, ele mostra o erro e não grava por cima.

Eles ficam no mesmo lugar do histórico e também são apagados ao desinstalar.

### Opções

![A tela de opções na parte das pastas, com duas fora da busca e duas de rede](docs/janela-opcoes.png)

Ctrl+P ou o menu Arquivo abrem as opções, divididas em partes para a tela não virar uma parede de caixas. Não há botão de salvar: cada mudança vale na hora, e a busca atrás da tela já mostra o efeito. Cada opção também está em algum menu.

Uma combinação de teclas abre o Snout de qualquer lugar. O Windows já oferece isso nos atalhos do menu Iniciar, sem gastar memória, mas quem atende a tecla é o Explorer, e nas seis vezes em que medi ele levou três segundos para abrir o programa. Por isso quem escolhe uma combinação fica com um processo de cerca de 1,5 MB esperando por ela, que começa junto com o Windows, e a janela aparece em cerca de 60 ms. Quem não escolhe não fica com processo nenhum. O Snout recusa uma combinação que já tem dono e as que o teclado usa para escrever: no brasileiro, Ctrl+Alt+Q é a barra.

As pastas fora da busca somem dos resultados com tudo o que há dentro, só para quem as escolheu. O índice é de todos os usuários do computador e continua inteiro, então isto serve para limpar a lista e não para economizar memória: cada busca leva cerca de 1 ms a mais. O rodapé diz quantas pastas estão de fora, porque sem esse aviso um arquivo dentro delas pareceria não existir.

As pastas de rede entram na busca por aqui, até dez, pela letra de uma unidade mapeada ou pelo nome do servidor. O serviço não tem como lê-las, porque quem tem a permissão é a conta de quem está usando o computador. Então é a janela que lê cada uma e manda a lista para ele: ao abrir, a cada minuto enquanto está à vista e logo depois de mexer num arquivo. Os nomes só aparecem para quem pôs a pasta. Se o servidor estiver desligado, continua valendo a última leitura.

O botão "Discos…", que também é uma linha do menu Arquivo, mostra cada disco e como ele está: na busca, sendo lido, fechado para o serviço ou de fora. Dali se tira um disco inteiro do índice, se põe de volta e se manda ler todos de novo. Isso é diferente das pastas fora da busca: o índice é um só, então o que muda ali muda para todos, e fica menor de verdade. Tirar o D: daqui levou o arquivo de 24 para 15 MB. Por isso só um administrador pode. A janela não é um, então ela abre o `snout-service` pedindo a confirmação do Windows, e quem confere é o serviço, que recusa o pedido de qualquer outro programa. Um disco de fora continua de fora depois de desligado e ligado de novo, porque o que fica guardado é o número que ele ganhou ao ser formatado, e não a letra. O último não sai. Enquanto os discos são lidos de novo a busca segue com o índice de antes, e cada um troca quando fica pronto. O que se perde é a data da última mudança, que recomeça vazia.

O seletor de pastas é o do Windows, aberto num processo só para ele, o mesmo de "Copiar para". Dentro da janela, ele deixava 5 MB para trás até ela fechar.

### Ícone perto do relógio

Vem desligado, e se liga em Opções ou em Exibir > Janela. Um clique nele traz a janela, e o botão direito também abre outra, abre as opções ou sai de tudo. Quem mostra o ícone é o mesmo processo que espera a combinação de teclas, para não haver dois, e ele começa com o Windows. Só com o ícone são 1,8 MB, contra 1,5 só com a combinação. Sair tira o ícone até a próxima vez que o Snout for aberto. O Windows 11 costuma pôr os ícones novos na setinha ao lado do relógio, e basta arrastá-lo para fora.

Fechar a janela continua encerrando o processo dela, e o ícone fica. Quem prefere encontrá-la como estava, com as abas e a busca, liga "Fechar guarda a janela no ícone": o X só esconde a última janela, que para de acompanhar os discos mas continua ocupando os 4,4 MB. Arquivo > Sair fecha de verdade.

### Atalhos de teclado

Qualquer comando dos menus pode ter a tecla que a pessoa quiser, inclusive os que não vêm com nenhuma. A tela abre por Opções ou pelo menu Ajuda, acha um comando pelo nome ou pelo menu em que ele fica, e a mudança vale na hora em todas as janelas. Os menus e a ajuda passam a mostrar a tecla nova.

Se a tecla já é de outro comando, a tela diz de qual e pede para apertar de novo, e aí ela troca de dono. Não dá para escolher uma que serve para escrever, como uma letra sozinha ou, no teclado brasileiro, Ctrl+Alt+Q, nem as que a janela usa para andar e editar. "Restaurar" devolve a um comando a tecla de fábrica, mesmo que ela esteja com outro.

Só o que mudou fica guardado. Quem não mudou nada não carrega nada a mais, e quem mudou recebe as novidades das próximas versões sem perder as suas escolhas.

### Vários itens de uma vez

![Três arquivos selecionados na lista, com a soma deles no rodapé](docs/janela-selecao.png)

A seleção funciona como no Explorer: Ctrl e Shift com o clique ou com as setas, um retângulo arrastado, Ctrl+A e inverter seleção. O rodapé passa a mostrar quantos itens estão selecionados e quanto ocupam, e copiar, recortar, levar para outra pasta, excluir, propriedades e o menu do Windows valem para todos, mesmo em pastas diferentes.

A lista muda sozinha quando o disco muda, e a seleção não pode escorregar para o vizinho. A janela guarda só as posições, em trechos, então selecionar setecentos mil itens pesa quase o mesmo que selecionar um. Quem sabe qual arquivo está em cada posição é o serviço, e é ele que leva a seleção de uma lista para a seguinte. Um arquivo renomeado ou movido no mesmo disco continua selecionado, e um apagado sai da seleção em vez de dar o lugar a outro.

Mandar mais de um item para a Lixeira pergunta antes, com os nomes e o tamanho, e abrir muitos de uma vez também. Cada ação aceita até 50 mil itens, e o menu do Windows até mil, porque ele examina um por um.

### Renomear vários

![A tela de renomear, com quatro fotos numeradas na ordem da lista](docs/janela-renomear.png)

F2 com um item troca o nome ali mesmo, na lista. Com vários, abre uma tela com o antes e o depois de cada um, que se refaz enquanto se digita.

O nome novo é um modelo: `praia <001>` numera os itens na ordem da lista, `<data> <nome>` põe a data de modificação na frente, e `<nome:1-8>`, `<nome:-4>` e `<nome:minúsculas>` ficam com um pedaço do nome ou mudam as letras. O botão Inserir mostra as partes que existem. Dá também para só trocar um trecho por outro, com expressão regular se for o caso, e aí `$1` é o que o primeiro grupo achou. A extensão fica como está, a não ser que o modelo diga `<ext>` ou que a troca seja pedida nela também.

O botão só acende quando todos os nomes valem. Um nome que o Windows não aceita, que já existe na pasta ou que ficaria igual ao de outro escolhido ganha um aviso, e a linha de baixo diz qual é o problema. Trocar `a` por `b` e `b` por `a` funciona: um deles passa por um nome provisório.

Quem troca é o Explorer, numa operação só, então um Ctrl+Z lá desfaz tudo de uma vez. Se um item não puder mudar, porque está aberto em outro programa, por exemplo, os que já tinham mudado voltam ao nome de antes. São até 5 mil itens de cada vez.

Nenhum arquivo é substituído. O nome pode ser ocupado depois de a tela conferir, e o Explorer, mandado não perguntar nada, poria um por cima do outro. Por isso a troca pede um nome livre em caso de choque: se o que ficou não é o pedido, ela para ali, devolve todos e diz em qual parou.

### No terminal

O `snout-cli.exe` faz a mesma busca num terminal e termina. O instalador o coloca junto dos outros, em `C:\Program Files\Snout`. Para chamá-lo só pelo nome, ligue "“snout-cli” em qualquer terminal", em Opções ou em Arquivo > Fora da janela, e abra um terminal novo:

```powershell
snout-cli ext:pdf "nota fiscal" -sort date -n 10
snout-cli -path . -filter imagens -name -size -width
snout-cli tamanho:>1gb -export-csv grandes.csv
snout-cli conteúdo:contrato -json | ConvertFrom-Json
snout-cli -path E:\ -export-efu hd-externo.efu
snout-cli -filelist hd-externo.efu ext:mkv
```

Os nomes das opções são os do `es.exe` do Everything onde ele tem uma igual, e `snout-cli -help` mostra todas: `-r` lê uma expressão regular, `-i`, `-a`, `-w` e `-p` mudam o jeito de comparar, `/a` escolhe pelos atributos com as letras do `dir`, e `-sort` e as colunas alcançam as quatro datas. A lista sai em texto, CSV, TSV ou JSON, com as mesmas propriedades que a janela sabe mostrar. As pastas fora da busca continuam fora, a não ser com `-all`. O código de saída é 0 quando deu certo, 6 quando não entendeu o pedido e 8 quando o serviço está parado. Não achar nada só é um erro com `-no-result-error`, e aí ele é 9.

A saída segue a página de código do terminal, que é a que o PowerShell e o `cmd` esperam de um programa, e `-utf8` troca isso. O `>`, o `<` e o `|` têm sentido próprio no `cmd`, então lá uma busca com eles vai entre aspas.

Aquela opção põe a pasta do Snout no PATH da conta de quem ligou, e o do computador inteiro não muda. Ela vem desligada, e desligar ou desinstalar tira só o que ela pôs: quem já tinha a pasta lá continua com ela.

A janela aceita as mesmas opções de busca: `snout.exe -path C:\Fotos -filter imagens -sort size praia` abre já com isso, ou entrega à que estiver aberta. Com `-new-tab` a busca vai para uma aba nova dela, e com `-new-window` para outra janela. O `-sort` aceita também as propriedades, como `-sort width`, mesmo sem a coluna delas na lista.

### No Explorer

Em Opções, ou em Arquivo > Fora da janela, dá para pôr uma linha "Pesquisar aqui com o Snout" no botão direito das pastas, dos discos e do espaço vazio dentro de uma pasta. Ela vem desligada, vale só para quem ligou e sai junto com o Snout. No Windows 11 ela fica em "Mostrar mais opções", porque o menu curto só aceita programas instalados de outro jeito.

É só um registro que o Explorer lê ao montar o menu, sem nada do Snout carregado dentro dele.

### Miniaturas

![As fotos da pasta de demonstração em grade, com as miniaturas](docs/janela-grade.png)

O menu Exibir troca a lista por uma grade, com miniaturas em três tamanhos, e Ctrl com a roda do mouse passa de um para o outro depois do maior [tamanho de texto](#tamanho-do-texto). É o mesmo controle do Windows em outro modo, então as teclas, a seleção, os menus e renomear funcionam igual. Parar o mouse em cima de um item mostra o nome inteiro, a pasta, o tamanho e a data.

Quem faz as miniaturas é o Windows, no mesmo cache que o Explorer usa, e a janela pede só as do que está na tela. Ficam guardadas essas e mais algumas vizinhas. As outras são apagadas conforme a lista anda, e voltar para a lista solta todas. De um arquivo do OneDrive que ainda não foi baixado aparece só o que já estiver no cache, porque rolar a lista não pode baixar uma pasta inteira.

Os ícones de programas e atalhos saem direto dos arquivos. Pedir ao Explorer seria mais curto, mas ele guarda cada um dentro da janela e não solta mais: rolar 377 atalhos levava a memória dela de 5 para 30 MB. Do jeito atual são 7.

### Tamanho do texto

Ctrl com a roda do mouse, Ctrl++ e Ctrl+- mudam o texto da lista, de 80% a 200% do tamanho que ele tem no Windows, e Ctrl+0 volta ao normal. As linhas e as colunas de tamanho, tipo e data acompanham, e o que estava na tela continua nela. Depois do maior tamanho, a roda passa para as miniaturas, e girando de volta a lista reaparece como estava. O tamanho fica guardado e vale para todas as janelas.

### O que aparece e o que o clique faz

Algumas coisas são gosto de cada um e ficam em Exibir e em Opções. A barra de menus, a de filtros e o rodapé podem sair da frente. Sem a barra, o Alt mostra os menus enquanto a pessoa os usa, e sem o rodapé os avisos de atalho criado e de lista exportada ainda aparecem por alguns segundos. F11 usa a tela inteira e, apertado de novo, põe a janela onde ela estava.

Na lista dá para alternar o fundo das linhas, abrir com um clique só, fazer o duplo clique na coluna da pasta abrir a pasta em vez do arquivo e escolher se a coluna do tamanho mostra bytes, KB, MB ou a unidade que ficar mais curta. Quem prefere começar com a tela limpa pode deixar a lista vazia até escrever alguma coisa, e limpar a busca ao minimizar ou ao guardar a janela no ícone. Um Ctrl+Z ainda a traz de volta.

Nada disso muda para quem não escolher, e nada é carregado a mais.

### Abas e janelas

![Três abas, cada uma com a sua busca e o seu filtro](docs/janela-abas.png)

Ctrl+T abre uma aba, e cada uma tem a sua busca, o seu filtro, o seu [jeito de comparar](#como-um-termo-é-comparado), a sua ordem, a rolagem e o que estava selecionado. Ctrl+Tab passa para a próxima, o botão do meio do mouse ou Ctrl+W fecha, e Ctrl+Shift+T traz de volta a última fechada, até dez. Com uma aba só a tira não aparece, e ninguém perde uma linha da lista por causa dela.

Só a aba da frente tem lista. As outras guardam o texto e pouco mais, e a busca é refeita na volta, em milissegundos: vinte abas somaram 0,5 MB. A seleção volta se os itens ainda forem os mesmos e não passarem de mil, ou se for a lista inteira.

Ctrl+N abre outra janela, com a busca vazia e o jeito da que estava na frente, e cada uma tem a sua busca, o seu filtro e a sua ordem. O título traz a busca, para dar para saber qual é qual na barra de tarefas. Todas ficam no mesmo processo: medido aqui, a segunda somou 0,2 MB, e num processo só dela somaria outros 4,4. O que se muda em Opções, nos favoritos ou no tema vale para todas na hora. Quem prefere abrir uma janela nova por fora, num atalho por exemplo, usa `snout.exe --new`.

### O visual

As cores são grafite e âmbar. O âmbar cheio marca só onde a pessoa está e o que ela escolheu, e o trecho buscado aparece grifado no nome e na pasta num tom mais fraco, porque se repete em todas as linhas. As medidas, os cantos, as cores e o porquê de cada regra estão em [docs/design.md](docs/design.md). Elas valem para todas as telas e para o instalador. Nos menus só a pintura é nossa: o texto, o teclado e os submenus continuam com o Windows, e o "Mais opções do Windows" fica inteiro com ele, porque o conteúdo é de outros programas. O tema acompanha o do Windows ou fica sempre no claro ou no escuro, conforme o que se escolhe em Opções ou em Exibir > Tema, e no alto contraste valem as cores que a pessoa escolheu lá. Nesse modo os menus são desenhados pelo próprio Windows e ficam sem ícones. A janela principal, a grade, a ajuda, as opções, a tela de organizar favoritos, os avisos, o instalador e o menu Editar foram conferidos com ele ligado, no tema Aquático, inclusive ligando e desligando com o Snout aberto. Os textos ficam em português quando o Windows está em português e em inglês nos demais.

![A mesma busca com o Windows no tema claro](docs/janela-clara.png)

A lista continua sendo o controle do Windows, que cuida do teclado, da rolagem e dos leitores de tela. Só o desenho das linhas é nosso, porque o dele não tem tema escuro nem sabe grifar um pedaço do texto.

A logo é um focinho de gato em quatro formas e três cores, sem degradê nem textura. A versão anterior tinha pelo, listras e sombra, e dizia coisa demais para um ícone. Quem desenha é o VectorCraft, comandado por um script, o `assets/logo.ps1`: mudar uma cor é mudar uma linha e rodar de novo. O original é o `assets/snout.svg`. De 16 a 32 pixels o desenho é refeito para cair em pixels inteiros, e em 16 e 20 ele perde os bigodes, que ali se embolariam com o nariz.

## Resultado

Medido em 28 e 29/12/2026, com C: e D: em NTFS, ao lado do Everything 1.5.0.1427b (Ryzen 7 9800X3D, 32 GB). Nos dois casos a conta junta serviço e janela. Os números do Snout são de 750 a 817 mil itens. Os do Everything são de duas horas diferentes: 90,4 MB pouco depois de instalado, com 725 mil itens, e 168,6 MB um dia depois, sem reiniciar, com 933 mil na lista dele.

| Memória | Snout | Everything |
|---|---|---|
| Privada, com a janela aberta | 6,3 a 8,1 MB | 90,4 a 168,6 MB |
| Privada, com a grade cheia de imagens | 10,7 MB | não medi |
| Privada, com a janela fechada | 1,7 a 3,3 MB | não medi |
| Privada, a mais com uma combinação de teclas | 1,3 a 1,5 MB | não medi |
| Privada, a mais com o ícone perto do relógio | 1,8 MB | não medi |
| Conjunto de trabalho, com a janela aberta | 36 a 57 MB | 132,2 a 215,8 MB |

O conjunto de trabalho varia porque inclui as páginas do índice que o Windows deixou na memória, e ele as retira quando precisa.

A grade custa um pouco mais. Num monitor de 1920x1080, com a janela maximizada e rolando milhares de imagens, ela foi de 4,5 para 13,6 MB no pior momento. De volta à lista, de 1 a 5 MB continuam lá até fechar: são as partes do Windows que leem fotos, vídeos e PDFs.

Outras duas situações gastam mais. Ordenar tudo por qualquer coisa que não seja o nome precisa de uma lista à parte, de uns 3 MB, que some ao voltar para o nome ou fechar a janela. Com tudo selecionado nessa ordem e o disco mudando, o total chegou a 10,7 MB. E abrir "Mais opções do Windows" soma uns 5 MB à janela, ou 8 com 900 arquivos selecionados. Uma parte disso, até 3 MB, continua lá até ela fechar. O histórico e os favoritos quase não pesam, porque são lidos do registro na hora: abrir mais de mil vezes o menu de um ou do outro, cheio, somou no máximo 0,2 MB à janela.

Do texto digitado até a lista mudar na tela foram de 6 a 18 ms. Inverter a seleção na lista inteira e ver a soma no rodapé levou de 2 a 20 ms. Dentro do serviço, buscar por tamanho ou data leva cerca de 3 ms, com curingas de 2 a 10 ms, filtrar por tipo 5 ms, ordenar tudo por tipo ou extensão 17 ms, por atributos 41 ms, e por pasta, tamanho ou data de 59 a 71 ms. Uma mudança no disco aparece sozinha em cerca de um segundo. Parado, o Snout quase não gasta processador. A janela tem 1,9 MB, o serviço 1,4, o `snout-cli` 1,5 e o índice cerca de 25, dos quais 7 são das datas de criação e de acesso, dos atributos e da última mudança. Ele é um arquivo mapeado, então o que não está sendo lido não precisa ficar na memória, e a privada do serviço não mudou. O instalador, com os três programas dentro, tem 5,1 MB.

O motor sozinho, comparado com o Everything em 29/12:

| | Snout | Everything |
|---|---|---|
| Itens | 817.218 | 933.197 |
| Busca por nome | 2,5 a 2,8 ms | 1,7 a 3,1 ms |
| Busca por caminho | 7,4 a 7,9 ms | 1,3 a 3,0 ms |
| Expressão regular | 7,1 a 8,0 ms | 13 a 42 ms |
| Ordenar todos os itens | 61 a 75 ms | listas prontas |

Os itens a mais do Everything não existem mais no disco: em cada busca, o Windows não achou nenhum dos que só ele listava. São pastas de compilação que foram apagadas inteiras e que ele ainda mostra. Na primeira comparação, item por item e com 710 mil deles, a diferença era de 3.007, pelo mesmo motivo. Fora isso as duas listas eram iguais, e nas datas de pasta em que os dois discordavam o Windows confirmou o Snout em 118 de 120.

Nas buscas por tamanho e data o Everything é mais rápido, de 0,4 a 2,6 ms, porque mantém listas prontas nessas ordens e o Snout não. Em 14 buscas desse tipo, as quantidades diferentes vinham de arquivos que já não existiam ou de tamanhos e datas que o Everything ainda não tinha atualizado. A única exceção foi um arquivo com data de 1601, que é como o Windows mostra um arquivo sem data. O Snout deixa esses fora de qualquer busca por data.

Durante a leitura completa ou a gravação de um índice novo, que também acontece quando um disco chega ou sai, a memória do serviço sobe para 75 a 100 MB por cerca de um segundo e volta.

## Limites conhecidos

- Num disco sem diário, uma mudança pode levar 15 segundos para aparecer, e mais num disco grande e lento. Numa pasta de rede, um minuto. Com a janela fechada nada disso é relido, e ao abrir a lista começa pela última leitura.
- Um item renomeado num disco sem diário, ou numa pasta de rede, sai da seleção: sem o diário não dá para saber que ele é o mesmo.
- CDs e imagens ISO ficam de fora. Um disco em ReFS é lido pasta por pasta, como um em exFAT: ele tem um diário, mas com números de arquivo de outro tamanho e sem a MFT para saber de quem eles são.
- Duas pastas do mesmo servidor mostram o nome dele duas vezes na lista.
- A busca no conteúdo não lê texto em imagens nem em PDF digitalizado. `conteúdo:` e as propriedades não se misturam com um pedaço do nome num `|` ou num grupo com `!`, nem valem depois de `contém:` ou junto de `repetidos:` e `máximo:`. Quando o disco muda, o que mudou é lido de novo a cada 5 segundos ou mais, e uma lista ordenada por propriedade é lida toda de novo.
- A conta de aberturas é pelo caminho. Um item movido, ou renomeado fora do Snout, começa de novo do zero.
- As colunas de "Mais colunas" ficam sempre depois das outras, na ordem em que foram marcadas, e a exportação delas demora o que demorar abrir cada arquivo.
- O painel de pastas mostra até 5 mil pastas por nível e não acompanha as que são criadas com o nível aberto. Ele limita a busca a uma pasta por vez, e não tem menu do botão direito.
- Arquivos vazios e hard links também contam como repetidos, e pastas nunca.
- Com a lista ordenada por uma coluna de "Mais colunas", `máximo:50` fica com os 50 primeiros pelo nome, porque a coluna só é lida depois.
- Do que o Everything pergunta sobre os parentes de um item, ficou de fora o que depende do que o índice não guarda, como quantas vezes um deles foi aberto (`child-run-count:`) e o número interno da pasta (`parent-frn:`). As listas numeradas (`child-file-list-0:`) também: `contém:<nomes:"a|b">` faz o mesmo. Uma busca olha até quatro parentes.
- Qualquer usuário do computador vê, pela busca, os nomes dos arquivos dos outros usuários. O conteúdo continua protegido pelo Windows.
- O tamanho de um arquivo que está aberto e crescendo, como um log, só é atualizado quando o programa o fecha, porque é aí que o diário avisa.
- As expressões regulares não têm `\1`, `(?=`, `(?<=` nem `\p{}`. Uma busca aceita até 16 delas, contando os termos com `maiusculas:`, `palavra:` e parecidos.
- `ext:` olha só o que vem depois do último ponto. Para `.tar.gz`, use `*.tar.gz`.
- No terminal, `-sort` por uma propriedade e as colunas dela abrem os arquivos um a um, e numa lista grande isso demora.
- Uma lista guardada não leva as colunas de "Mais colunas", nem a data de acesso, porque o formato do Everything não tem onde pôr.
- A busca pelo navegador não tem HTTPS nem usuários diferentes, e um programa de outro aparelho precisa entrar pela página da senha antes de pedir o JSON. Os servidores FTP e ETP do Everything não foram feitos.
- "Abrir com" vale para um item por vez.
- "Copiar a linha" só leva uma coluna de "Mais colunas…" quando ela já foi lida em todas as linhas escolhidas, o que acontece com as que passaram pela tela. Copiar pela metade pareceria que o arquivo não tem aquele dado.
- Ao renomear vários numa pasta de rede, um nome que já existe só aparece na hora da troca, que aí não muda nenhum, porque perguntar ao servidor a cada letra travaria a tela. Nas expressões regulares dessa tela não há como olhar para a frente ou para trás, dar nome a um grupo nem repetir o que um grupo achou dentro da própria expressão.
- Copiar uma pasta junto com um arquivo de dentro dela cria os dois no destino: a pasta completa e o arquivo solto ao lado. Ao mover, o arquivo vai só com a pasta.
- "Copiar para" e "Mover para" não valem para um disco inteiro e vêm sem atalho de teclado.
- O atalho vai sempre para a área de trabalho. Para criar um ao lado do arquivo, há o "Criar atalho" do Explorer, em "Mais opções do Windows".
- Um item renomeado mais de uma vez com o Snout minimizado sai da seleção.
- A data do último acesso só se atualiza no índice quando o arquivo muda ou o disco é lido de novo, e a da última mudança começa quase vazia: ela só existe para o que mudou depois que o índice foi feito, ou um pouco antes.
- Com o rodapé escondido, nada diz que há pastas fora da busca ou um jeito de comparar ligado.
- "Limpar a busca ao fechar ou minimizar" limpa a aba da frente, e as outras ficam como estavam.
- Só dá para limpar o histórico todo de uma vez.
- A ordenação da lista não vai junto com o favorito. A ordem deles muda por botões ou pelo teclado, sem arrastar, e uma pasta não tem outra dentro. Para mudar a busca de um, é preciso tirar e guardar outra.
- São até 30 pastas fora da busca, e elas são guardadas pelo caminho: uma que mude de nome ou de lugar volta a aparecer. O tamanho mostrado nas pastas que as contêm não muda.
- Não dá para tirar da busca o único disco que resta. Se os outros é que saírem do computador depois, a lista fica vazia, diz por quê, e o disco de fora continua podendo voltar. Um disco de fora que não está ligado não aparece na tela dos discos: para o pôr de volta, é preciso ligá-lo.
- Se outro programa ficar com a combinação de teclas antes do Snout, só a tela de opções avisa.
- Cada comando tem um atalho só entre os que a pessoa escolhe, de um aperto só, e ele não vale com outra tela do Snout aberta. As teclas das setas, do Tab, do Esc e as de editar texto não mudam.
- O instalador não tem assinatura digital. Quem baixar pela internet vai ver o aviso do SmartScreen.
- Num volume sem diário, o serviço liga um de até 32 MB. Esse caso não foi testado, porque os dois discos daqui já tinham.

## Como instalar

Precisa do Rust estável com as ferramentas de compilação da Microsoft. Para gerar o instalador:

```powershell
powershell -ExecutionPolicy Bypass -File empacotar.ps1
```

O `snout-setup.exe` que sai daí é um arquivo só. Ele copia os programas para `C:\Program Files\Snout`, registra e liga o serviço, cria o atalho no menu Iniciar e entra na lista de aplicativos do Windows, por onde também se remove. Abrir de novo com uma versão mais nova atualiza e aproveita o índice.

![O instalador, aqui atualizando um Snout que já estava no computador](docs/instalador.png)

A janela do instalador roda como a pessoa que a abriu, e só a cópia pede administrador. Assim o Snout que abre no fim não herda o privilégio. Para instalar sem janela, `snout-setup.exe --apply` num terminal de administrador.

Remover apaga o programa, o serviço, o índice, o histórico, os favoritos e as opções, e desfaz o que a pessoa ligou em Arquivo > Fora da janela. O Windows não deixa apagar um programa enquanto ele roda, então o próprio desinstalador vai para a pasta temporária do sistema e some quando o computador reiniciar. O registro do serviço fica em `data\service.log`, na pasta da instalação.

## Como usar

F1 mostra os exemplos mais comuns, separados pelo que se quer fazer. Clicar num deles já faz a busca, e Ctrl+Z traz de volta o que estava escrito.

![A ajuda, com os exemplos em grupos](docs/janela-ajuda.png)

O que mais se usa no campo de busca. A lista completa está em [docs/busca.md](docs/busca.md).

| Escrevendo | Acha |
|---|---|
| `foto praia` | nomes com os dois pedaços, em qualquer ordem |
| `"nota fiscal"` | o trecho inteiro, com o espaço |
| `fotos\praia` | olha também a pasta |
| `d: contrato` | só nesse disco |
| `*.jpg` | o nome inteiro, com `*` no lugar de qualquer coisa e `?` no de uma letra |
| `ext:pdf;docx` | só arquivos com uma dessas extensões, e `ext:doc*` para as parecidas |
| `foto\|vídeo` | um ou outro |
| `<foto praia>\|vídeo` | os que têm foto e praia, ou então vídeo. Também com parênteses: `(foto praia)\|vídeo` |
| `c:\projetos\**\*.toml` | o `**` passa por quantas pastas houver no meio |
| `maiusculas:Foto` | diferencia maiúsculas; `acentos:avó` diferencia acentos, e `ascii:` compara as letras como estão, menos as maiúsculas de A a Z |
| `palavra:rio` | só a palavra inteira. `prefixo:` e `sufixo:` pedem só o começo ou o fim dela |
| `comeca:nota` e `termina:final.docx` | o começo e o fim do nome; `exato:notas.txt` é o nome inteiro |
| `caminho:fotos` | procura também nas pastas acima, e `nopath:` só no nome |
| `regex:^img_\d+` | uma expressão regular. Com `\\` ou `:` nela, olha o caminho inteiro |
| `!backup` | tira o que tem isso, e vale com qualquer termo: `!*.tmp`, `!c:\windows\`, `!pasta:` |
| `tamanho:>1gb` | também `<`, `>=`, `<=`, faixas como `1mb..5mb`, e `b`, `kb`, `mb`, `gb` ou `tb` |
| `data:hoje` | também `ontem`, `semana`, `mês`, `ano` e `7dias`, que conta com hoje |
| `data:15/06/2024` | também `06/2024`, `2024`, `2024-06-15`, `15/06`, e com `>`, `<` ou `..` como no tamanho |
| `data:ontemT14:30` | uma hora ou um minuto de um dia, e `data:9:00..10:30` de hoje. `data:2horas` conta de agora para trás |
| `criação:hoje`, `acesso:>2024`, `mudou:1hora` | as outras datas, com os mesmos valores: a de criação, a do último acesso e a de quando o Snout viu a mudança |
| `atributos:oculto`, `atributos:rh` | pelos atributos do arquivo |
| `repetidos:` | os que têm outro com o mesmo nome e tamanho, dentro do resto da busca |
| `imagem:`, `vídeo:`, `documento:` | só esse tipo, como nos filtros da barra |
| `contém:*.psd` | pastas que têm um arquivo desses. `vazia:` acha as que não têm nada |
| `irmão:*.psd` | o que tem um desses na mesma pasta. `pai:<…>`, `ancestral:<…>` e `descendente:` olham para cima e para baixo |
| `dentro:c:\fotos` | só o que está direto nessa pasta |
| `máximo:50` | só os primeiros da lista |
| `conteúdo:"nota fiscal"` | arquivos com esse texto dentro, lidos um a um entre os que o resto da busca achou |
| `largura:>1920` | fotos e vídeos por `largura:`, `altura:` ou `dimensões:1920x1080` |
| `duração:>10min` | também `1h30min`, `2:30`, e com `>`, `<` ou `..`; `taxadebits:>192kbps` e `fps:60` |
| `artista:caetano` | também `álbum:`, `título:`, `gênero:`, `ano:`, `faixa:`, `compositor:`, `autor:`, `assunto:`, `tag:` e `comentário:` |
| `câmera:canon` | também `lente:`, `iso:>800`, `abertura:`, `orientação:` e `tirada:2024`, que aceita o mesmo que `data:` |
| `aberturas:>3` | o que foi aberto mais de 3 vezes pelo Snout, e `aberto:hoje`, que aceita o mesmo que `data:` |
| `md5:9001…` | o arquivo com essa soma; também `crc32:`, `sha1:` e `sha256:` |
| `prop:System.Author:ana` | qualquer propriedade do Windows, pelo nome que aparece em "Mais colunas" |
| `\\servidor\ contrato` | só nas pastas de rede desse servidor |
| `arquivo:` e `pasta:` | só um dos dois, sozinhos ou grudados num nome: `pasta:fotos` |

`ext:` também pode ser `extensão:`. Em inglês são `size:`, `date:` ou `dm:`, `created:` ou `dc:`, `accessed:` ou `da:`, `changed:` ou `rc:`, `attributes:` ou `attrib:`, `file:`, `folder:`, `content:`, `repeated:`, `width:`, `height:`, `dimensions:`, `duration:`, `bitrate:`, `artist:`, `album:`, `title:`, `genre:`, `year:`, `camera:`, `datetaken:`, `runcount:` e `daterun:`, com `today`, `yesterday`, `week`, `month`, `year` e `7days`. Os jeitos de comparar são `case:`, `diacritics:`, `ascii:`, `wholeword:` ou `ww:`, `prefix:`, `suffix:`, `startwith:`, `endwith:`, `wfn:` ou `exact:`, `path:` e `regex:`.

As teclas que vêm de fábrica, e que se trocam em [Atalhos de teclado](#atalhos-de-teclado):

| Tecla | O que faz |
|---|---|
| Setas, Page Up e Page Down | anda na lista sem sair do campo de busca |
| Shift com as setas ou o clique | seleciona do último item até este |
| Ctrl com o clique | põe ou tira um item da seleção |
| Ctrl+A, com a lista em foco | seleciona tudo |
| Enter ou duplo clique | abre |
| Ctrl+Enter | mostra na pasta |
| Ctrl+C | copia o arquivo e o caminho: o Explorer cola um, um editor de texto cola o outro |
| Ctrl+Shift+C | copia só o caminho |
| Ctrl+X | recorta o arquivo |
| F2 | renomeia, e com vários itens abre a tela do antes e depois |
| Del, com a lista em foco | manda para a Lixeira |
| Shift+Del, com a lista em foco | exclui de vez, depois de perguntar |
| Alt+Enter | abre as propriedades |
| Ctrl+1 a Ctrl+9 | troca o filtro, na ordem da barra |
| Ctrl+Shift+1, 2 e 3 | mostra miniaturas enormes, grandes e médias |
| Ctrl+Shift+6 | volta para a lista com detalhes |
| Ctrl+Shift+P | mostra ou esconde o painel de visualização |
| Ctrl+B | mostra ou esconde o painel de pastas |
| F11 | usa a tela inteira, ou volta ao tamanho de antes |
| Alt | mostra a barra de menus, se ela estiver escondida |
| Ctrl com a roda do mouse | passa pelos tamanhos do texto e das miniaturas |
| Ctrl++, Ctrl+- e Ctrl+0 | aumenta, diminui e volta ao normal o texto da lista |
| Ctrl+I, M, U e R | na busca inteira, diferencia maiúsculas, diferencia acentos, olha o caminho todo e lê o campo como expressão regular |
| Ctrl+Shift+B | na busca inteira, pede a palavra inteira. No Everything é Ctrl+B, que aqui abre o painel de pastas |
| Ctrl+F | volta para o campo de busca |
| Alt+↓ | mostra as últimas buscas |
| Ctrl+D | põe a busca atual nos favoritos, ou tira |
| Ctrl+Shift+D | organiza os favoritos |
| Ctrl+J | mostra as mudanças recentes |
| Ctrl+T, Ctrl+W e Ctrl+Shift+T | abre uma aba, fecha a da frente e reabre a última fechada |
| Ctrl+Tab e Ctrl+Shift+Tab | passa para a próxima aba ou para a anterior |
| Ctrl+N | abre outra janela |
| Ctrl+S | exporta a lista |
| Ctrl+O | abre uma lista guardada |
| Ctrl+P | abre as opções |
| Tab | passa pela busca, pelos filtros, pelas pastas, pela lista e pelo texto do painel |
| F1 | mostra a ajuda, com exemplos para clicar |
| Esc | limpa a busca, depois o filtro, e por fim fecha a aba ou a janela |

No campo de busca, Del apaga letras e nunca arquivos, e Ctrl+A seleciona o texto. Para excluir pelo teclado, a lista precisa estar em foco e com algum item selecionado.

## Para desenvolver

O exemplo `pasta` faz o papel do serviço com uma pasta comum, sem administrador. Com o Snout instalado, pare antes o serviço `snout`, porque os dois usam o mesmo canal:

```powershell
cargo run --example pasta -- C:\alguma\pasta
cargo run
```

Na versão de desenvolvimento, `SNOUT_TEMA=claro` ou `escuro` e `SNOUT_IDIOMA=ingles` mostram o outro tema e o outro idioma sem mexer no Windows, `SNOUT_TEMA` também aceita `aquatico`, `deserto`, `crepusculo` e `noturno`, com as cores dos temas de contraste do Windows 11, `SNOUT_ESCALA=150` mostra tudo como num monitor a 150%, e `SNOUT_MESA` diz em que pasta criar os atalhos, para não encher a área de trabalho.

O motor também funciona pela linha de comando, com `index`, `search` e `watch`. `cargo run --release --bin snout-service` mostra como usar cada um.

## Testes

```powershell
cargo test
```

O principal é uma simulação: um disco falso muda ao acaso (cria, move, faz hard link, apaga com o arquivo em uso, reaproveita registros) e o motor acompanha pelo diário, sempre atrasado como na vida real. No fim, a lista, os tamanhos, as datas, as buscas, os filtros, os limites de tamanho, as quatro datas, os atributos, a soma do rodapé e as dez ordens têm de bater com uma conferência direta. Os curingas, o `|`, o `!`, os grupos, o `ext:` e as expressões entram em buscas montadas ao acaso, com até três exigências de até três opções cada, e cada termo tem a sua conferência direta. `SNOUT_SEMENTES=1000` com `cargo test --release` faz uma varredura longa. O motor de expressões também é comparado com o jeito lento de casar uma expressão, em milhares delas montadas ao acaso.

O mesmo disco falso testa o serviço, com a conversa passando por um pipe de verdade: várias janelas ao mesmo tempo, disco com defeito, diário perdido, índice estragado e o serviço caindo e voltando com a janela aberta. Também é nele que a seleção é cobrada: depois de cada mudança, todo item selecionado tem de ser o mesmo arquivo de antes, e quem só trocou de nome ou de pasta tem de continuar lá. Do lado da janela, milhares de teclas e cliques ao acaso num controle de lista de verdade conferem se ela sabe o que está marcado.

O mesmo disco falso também faz o papel do que não tem diário: ele muda ao acaso, é relido inteiro e comparado com o índice, entra e sai enquanto o outro segue em dia, e o resultado passa pela mesma conferência direta. A rede é testada com duas pessoas ligadas ao mesmo serviço: o que uma pôs não pode aparecer para a outra em busca nenhuma, uma lista estragada não derruba a que já valia, e religar o serviço não perde nada.

A leitura do conteúdo é testada com documentos de verdade, em cada codificação e com o texto cortado bem na divisa entre dois pedaços, e o processo preso é cobrado de fora: ele não pode gravar, abrir outro programa nem sobrar depois do fim. As propriedades são lidas de uma foto e de um som de verdade, por esse mesmo processo, e as somas são conferidas com os valores publicados de cada conta. A divisão da busca entre o serviço e quem abre os arquivos também entra na simulação: buscas montadas ao acaso, com grupos, `|`, `!` e jeitos de comparar, têm de achar divididas o mesmo que achariam inteiras, ou ser recusadas.

Renomear vários é testado com arquivos de verdade: dois que trocam de nome entre si, uma fila em que cada um fica com o nome do seguinte, e um arquivo preso no meio, que tem de fazer todos os outros voltarem. O nome ocupado é testado na ida e na volta, com arquivo e com pasta, e num caminho de mais de 260 letras, conferindo o conteúdo dos dois. Num caminho `\\localhost`, e com outro programa criando o arquivo durante a troca, foi conferido à mão, 300 vezes em cada lugar.

O `snout-cli` é testado de fora, o programa inteiro conversando com um serviço de faz de conta sobre uma pasta criada na hora: o que ele escreve em cada formato, o código com que termina e a busca que precisa abrir os arquivos. A mudança no PATH é feita numa chave de teste, e confere que o resto do valor fica como estava e que só sai o que o Snout pôs. O aviso que o Windows espalha depois dela não tem teste.

Uma lista guardada é escrita por ele e lida de volta sem o serviço e com um dos arquivos já apagado, e tem de responder igual. As datas são mudadas em arquivos de verdade, conferindo que só mudam as pedidas, e o texto delas é lido de volta em seis regiões.

A busca pelo navegador é testada com conexões de verdade, só neste computador: o que chega torto é recusado, um endereço de fora não lê nada, uma cópia que só existe na pasta de rede de alguém não aparece nem pela contagem dos repetidos, um nome de arquivo com código não vira código na página, e com senha nada aparece antes dela, e sem senha uma pasta de rede que está no índice não aparece de jeito nenhum. Atender outros aparelhos não foi testado, porque abriria a pergunta do firewall. Também ficaram para conferir à mão a escolha da lista na janela de abrir arquivo, o terminal que se abre na pasta e colar numa planilha a linha copiada.

A grade passa pelas mesmas teclas e cliques ao acaso, e as contas dela são comparadas com as do controle, porque é por elas que a janela sabe quais miniaturas pedir. As miniaturas são testadas com arquivos de verdade, e um teste num processo à parte confere que os ícones de 240 programas não ficam na memória.

A lista das mudanças recentes também sai do disco falso, e é comparada com o que alguém que soubesse de cor cada pasta contaria, inclusive depois de um registro apagado passar a ser de outra pasta. Duas pastas de verdade, uma aberta e uma que não deixa olhar dentro, conferem que a permissão perguntada é a da pessoa e não a do serviço.

Tirar um disco, pôr de volta e ler tudo de novo também passam pelo disco falso, com alguém que é administrador e alguém que não é. Nos discos de verdade isso foi conferido à mão, com o serviço rodando num terminal: sem administrador o pedido voltou recusado, e com ele o D: saiu e voltou sem o C: ser relido.

O começo dos dias é conferido no fuso deste computador, um a cada três de 1995 a 2038, contra a data que o Windows mostra, porque com horário de verão a meia-noite pode nem existir. E toda data que a lista mostra, em cinco regiões, tem de achar o próprio arquivo quando copiada para a busca.

Os menus, os atalhos, as colunas, as preferências, o histórico, os favoritos e o menu do Explorer têm testes próprios. O do histórico escreve e apaga texto com um relógio falso, para conferir o que conta como busca. O dos favoritos enche a lista, muda nomes e ordem, estraga o registro e confere que nada se perdeu, nem uma linha gravada por outra versão. Outro confere que a memória usada por uma busca grande volta para o Windows. Os programas compilados também são conferidos, porque o ícone e a ficha de versão são montados byte a byte no `build.rs` e um erro ali não quebra a compilação. As pastas fora da busca entram na simulação do disco, contra uma conferência direta do caminho de cada item, e o processo que espera a combinação de teclas é aberto e fechado de verdade. Os atalhos também passam pelo processo deles, com outra pasta no lugar da área de trabalho. A dica do campo de busca é conferida ponto a ponto num campo de verdade, que recebe cliques, teclas e o mouse, porque ele se redesenha sozinho e já a apagou uma vez. O texto marcado passa pela mesma conferência: o azul do Windows não pode aparecer nem por um instante durante o arraste, e as letras não podem andar. O retângulo que se arrasta na lista também não pode ser azul. Outro teste recusa medida ou cor escrita direto em qualquer arquivo que desenhe, fora das regras do visual, e os botões, os campos e as caixas de marcar têm os estados conferidos: com o teclado, com o mouse, apertado e apagado, conforme o caso. Nos menus, os testes conferem que o texto continua dentro de cada linha, que nenhum ícone se repete no mesmo menu e que todos existem no Windows 10 e no 11.

As abas, os atalhos trocados, as pastas de favoritos, as sugestões e o limite de pasta têm a lógica testada à parte da janela, e a árvore de pastas também num controle de verdade. O uso de cada uma foi conferido por um roteiro que abre o Snout numa área de trabalho invisível, com o índice real: teclas, cliques, a borda puxada, a tela cheia, os menus chamados pelo Alt e o ícone numa barra de tarefas de mentira, com fotos no claro, no escuro e num tema de contraste. Na barra de verdade o ícone foi conferido com o mouse: a figura, o lugar dele, o menu, o clique que traz a janela e ele continuar lá com ela fechada. Na primeira vez a figura saiu em branco, como a de qualquer programa aberto naquele dia, porque o Explorer estava com 9.999 dos 10 mil objetos de desenho que o Windows permite. Com ele reiniciado ela apareceu. Para saber se era o Snout que os gastava, abri e fechei a janela 20 vezes, pus e tirei o ícone 15 e rodei a suíte inteira, e a conta do Explorer não subiu. Faltou ver tudo isso com um leitor de tela.

Os discos de verdade têm um teste que precisa de administrador, e por isso fica fora do `cargo test` comum. Ele cria um disco virtual com um pedaço em exFAT, um em FAT32 e um em NTFS, mexe nos três ao mesmo tempo, tira cada um e confere que o serviço não releu os discos do computador nem deixou nenhum preso:

```powershell
powershell -ExecutionPolicy Bypass -File tests\disco-virtual.ps1
```

Com `-refs` no fim, o disco virtual é um só, em ReFS, do jeito que o Windows 11 formata uma unidade de desenvolvimento. Foi ele que mostrou que um disco recém-formatado e sem nada dentro era tratado como um disco com defeito.

As pastas de rede foram conferidas à mão no programa instalado, com um caminho `\\localhost` deste mesmo computador: entrar, sumir, um arquivo novo aparecer no minuto seguinte, renomear pela janela e deixar de fora uma pasta de dentro. Um pendrive de verdade, com um pedaço em exFAT e outro em FAT, também foi conferido no programa instalado: as contagens bateram com as do Windows, um arquivo criado ou apagado por fora apareceu em até 2 segundos, um renomeado por fora levou 15, e com a janela aberta o Windows conseguiu reservar o disco, que é o que ele precisa para ejetar. Foi ejetando esse pendrive que apareceu que ele continuava na lista. A correção foi conferida com ele ainda encaixado, reiniciando o serviço, e o teste automático usa um aparelho de mentira para a mídia que sai com o serviço no ar. Faltou testar com outro computador na rede e com um servidor que cai no meio da leitura. O painel, a exportação e os repetidos foram vistos nos dois temas ou nos dois idiomas, e o painel também a 150%.

Ficam fora da suíte o acesso ao volume e o registro do serviço, que precisam de administrador, apertar a combinação de teclas, o seletor de pastas e o desenho das janelas. Copiar e mover pelo Explorer têm testes com arquivos de verdade, e o que envolve o seletor foi conferido à mão. Guardar uma planilha e uma lista, abrir a lista de volta e desistir de cada pergunta também. Copiar e mover foram vistos com um item, vários e 3 mil de uma vez, a mesma pasta, nomes repetidos, uma pasta para dentro dela mesma e o Snout fechado no meio de uma cópia de 6 GB. Faltou ver o pedido de administrador ao levar algo para uma pasta protegida, e o Ctrl+Z depois de uma cópia ou de um atalho. Os atalhos foram conferidos com um, seis e 300 itens, com o Snout fechado logo depois de pedir e com uma pasta que não aceita gravação. Os menus, os filtros, as buscas por tamanho e data, o histórico, os favoritos, renomear, excluir, recortar e as propriedades foram conferidos à mão numa pasta de demonstração, com um e com vários itens, e o visual nos dois temas e nos dois idiomas. A estrela e a seta do campo, e os botões, a lista e as caixas de marcar das opções, que acendem com o mouse em cima, foram vistos com o mouse de verdade nos dois temas. As linhas dos menus também, e neles foram conferidos as letras, as setas, Enter e Esc, um menu mais alto que o monitor, a troca de tema e de escala com a janela aberta e o que o Windows entrega a um leitor de tela, que é igual ao de antes. As telas também foram vistas a 125% e a 150%, e as páginas do instalador, com o andamento e o erro, num programa à parte que só fingia instalar. A tela de organizar os favoritos foi usada só pelo teclado e pelos botões, até esvaziar a lista, e aberta 25 vezes seguidas sem deixar memória para trás. As opções também foram conferidas, com o índice real, a combinação apertada com o Snout fechado e minimizado, e o instalador atualizando com ela em uso. Faltou reiniciar o computador para ver a espera começar com o Windows. A grade foi conferida do mesmo jeito, também com arquivos aparecendo, mudando e sumindo com ela aberta. A caixa do "Abrir com", um leitor de tela e miniaturas de arquivos que estão só na nuvem não foram testados.

A versão com os três programas entrou por cima da anterior em 29/12/2026, em silêncio, e o que a pessoa tinha escolhido continuou lá. As outras partes da instalação foram conferidas à mão um dia antes, pela janela e em silêncio: instalar, atualizar com o serviço no ar, remover com a busca aberta sem deixar pasta, atalho nem registro, e derrubar o serviço para ver o Windows religá-lo em 5 segundos. Não foi testado responder "Não" ao pedido de administrador, que o Windows daqui está configurado para não fazer, nem um monitor com outra escala. O acesso ao volume é conferido por um comparador, com o Everything aberto. Num terminal de administrador:

```powershell
cargo run --release --bin snout-service -- index C:\index.snout C D
cargo run --release --example comparar -- tudo C:\index.snout
```

Ele confere item por item, cria e apaga arquivos numa pasta de teste ao lado do índice e compara o índice acompanhado com uma leitura nova do disco. Quando os dois programas discordam, quem decide é o próprio Windows. Com `buscas` no lugar de `tudo` ele confere só as buscas. As 55 da lista e outras 43, com expressões, grupos, jeitos de comparar, `contém:`, `pai:`, profundidade e contagens, acharam os mesmos itens nos dois, com três exceções. A maior são os itens que o Everything ainda mostrava e já não existiam. Outra são tamanhos e datas que ele não tinha atualizado: uns cem arquivos que para ele estavam vazios têm no disco o tamanho que o Snout diz. A última são os tipos, porque as listas de extensões não são as mesmas, e para ele um `.ts` de código é vídeo. As buscas por atributo e por data de criação não foram comparadas, porque ele não respondeu em 10 segundos à primeira delas.
