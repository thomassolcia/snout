# O que o Snout faz

Cada função e o porquê das escolhas. O que se pode escrever no campo está em [A linguagem de busca](busca.md), as teclas em [Teclas](teclas.md) e o que ainda não funciona bem em [Limites conhecidos](limites.md).

## A ajuda

F1 mostra os exemplos mais comuns, separados pelo que se quer fazer. Clicar num deles já faz a busca, e Ctrl+Z traz de volta o que estava escrito.

![A ajuda, com os exemplos em grupos](janela-ajuda.png)

## Filtros, ordens e menus

A barra abaixo da busca mostra só um tipo de item: pastas, documentos, imagens, vídeos, áudio, compactados, programas ou código. O tipo sai da extensão, e a lista de extensões fica em `src/kind.rs`. A lista pode ser ordenada por nome, pasta, tipo, extensão, tamanho, atributos ou por qualquer uma das quatro datas, pelo título da coluna ou pelo menu. Cada coluna fora o nome pode ser escondida, e as de criação, último acesso, última mudança e atributos começam assim.

O rodapé soma o tamanho do que a busca achou. Se uma pasta e um arquivo de dentro dela aparecem juntos, o arquivo conta uma vez só. É a soma dos tamanhos, e não o espaço no disco: um arquivo do OneDrive que ainda não foi baixado entra com o tamanho inteiro.

![O menu do botão direito em cima de um arquivo](janela-menu.png)

O botão direito traz as ações do dia a dia. Renomear acontece na própria lista, e excluir manda para a Lixeira pelo Explorer, com o Ctrl+Z e os avisos de sempre. O menu completo do Explorer, com o que os outros programas penduram nele, fica em "Mais opções do Windows". Ele só é montado quando alguém o abre, porque carrega partes desses programas para dentro da janela.

Dentro de um campo de texto o menu também é o do Snout: desfazer, recortar, copiar, colar, apagar e selecionar tudo. O do Windows trazia ainda os caracteres de controle Unicode e o sentido da leitura, que saíram. Colar um texto com esses caracteres continua funcionando.

"Copiar para" e "Mover para" perguntam a pasta e levam os itens até ela, um ou vários, de qualquer lugar. Quem pergunta e quem copia é um processo à parte, que abre nessa hora e some quando termina. Dentro da janela, a cópia deixava quase 3 MB que só saíam ao fechar. Assim também dá para fechar o Snout no meio de uma cópia grande. O andamento e as perguntas sobre nomes repetidos são os do Explorer.

"Mudar as datas…", no menu Arquivo, troca quando um item foi modificado, criado e aberto pela última vez, em um ou em vários de uma vez. O que ficar em branco não muda. Fica fora do botão direito de propósito: é raro, e o Ctrl+Z do Explorer não desfaz, como a própria tela avisa.

"Copiar outros dados" leva para a área de transferência a pasta de cada item, uma vez só mesmo que vários estejam nela, o nome sem a extensão ou a linha inteira, com o título das colunas, pronta para colar numa planilha. "Abrir o terminal aqui" abre o Terminal do Windows na pasta do item, ou o PowerShell se ele não estiver instalado. Os dois são chamados pelo caminho inteiro, porque só com o nome o Windows procura primeiro na pasta aberta, e um programa que alguém deixou lá rodaria no lugar deles.

"Criar atalho na área de trabalho" põe lá um atalho para cada item selecionado, com o nome que o Explorer daria. O rodapé avisa quando eles ficam prontos, porque a área de trabalho costuma estar atrás das janelas, e com mais de 15 itens o Snout pergunta antes. Eles também saem do processo à parte: feito dentro da janela, um atalho só já deixava 1,5 MB nela.

A janela lembra tamanho, posição, colunas, ordem e se estava em lista ou em grade. O filtro não: abrir já escondendo arquivos seria um jeito fácil de achar que alguma coisa sumiu.

## Curingas, extensões, "ou" e "não"

![Contratos, notas e recibos, sem os arquivos do Word](janela-curingas.png)

`*.jpg`, `ext:pdf;docx`, `foto|vídeo` e `!backup` seguem o Everything, para quem vem dele não reaprender nada. O `|` junta antes do espaço: `praia foto|vídeo` pede praia, e mais uma das outras duas. Com `*` ou `?` o termo passa a ser o nome inteiro, porque sem isso `*.jpg` acharia também `praia.jpg.txt`.

O `*` não atravessa pastas. `fotos\*.jpg` acha o que está direto em `fotos`, e `fotos\ *.jpg`, com o espaço, também o que está mais fundo. O `**` atravessa: `c:\projetos\**\notas.txt` acha esse arquivo em qualquer nível. O `!` só vale no começo da palavra, então `oi!` continua sendo um nome, e entre aspas ele é uma letra como as outras.

Num ponto o Snout é diferente de propósito. Quem escreve `foto|` ou `foto !` ainda está no meio da frase, e até a palavra seguinte chegar a lista continua mostrando `foto`. O Everything mostraria tudo num caso e nada no outro.

## Como um termo é comparado

Maiúsculas e acentos não fazem diferença, e um termo pode estar em qualquer pedaço do nome. Uma palavra com `:` na frente muda isso só para ele: `maiusculas:Foto`, `acentos:avó`, `palavra:rio`, que não acha `horário`, ou `comeca:` e `termina:`. Elas se juntam, como em `arquivo:maiusculas:Foto`, e valem para um grupo inteiro em `maiusculas:<Foto Praia>`. Com `no` ou `sem` na frente, desligam. São as mesmas do Everything, também com o nome em português.

O submenu "Comparar os nomes", em Pesquisar, liga as cinco mais comuns para a busca inteira, quase todas com as teclas do Everything. O que está ligado é da aba, como o filtro: uma pode ler o campo como expressão enquanto a do lado diferencia maiúsculas, e cada uma continua como estava ao trocar de aba ou ao reabrir uma fechada. Uma aba ou uma janela nova começa como a que estava na frente, e o Snout aberto outra vez, como a última que fechou. Um jeito de comparar esquecido ligado esconderia arquivos sem dizer por quê, então o rodapé mostra os que estão valendo.

Uma busca que já vem pronta não herda nada disso. Um favorito guarda no próprio texto o que estava ligado, e um exemplo da ajuda ou uma busca aberta de fora acham sempre a mesma coisa. Quem escolhe uma pasta no painel com o campo lido como expressão também não a perde: ela passa a estar escrita, com `regex:` e aspas, e a pasta entra ao lado.

## Expressões regulares

`regex:^img_\d+\.jpg$` ou `expressao:` procura por uma expressão, que vai até o próximo espaço. O `|` e os parênteses são dela, e aspas deixam pôr um espaço no meio. Sem mais nada ela não diferencia maiúsculas nem acentos, como o resto da busca, e vale para um pedaço do nome: para o nome inteiro, `^` no começo e `$` no fim. Com `\\` ou `:` dentro, ela olha o caminho inteiro, como em `regex:^c:\\users\\.*\.log$`.

O motor é do próprio Snout. As bibliotecas comuns tentam um caminho de cada vez e voltam atrás quando ele não dá certo, e uma expressão curta como `(a+)+b` pode levar anos num nome comprido. O serviço atende qualquer usuário do computador com a conta do sistema, então isso seria um jeito fácil de travá-lo. Aqui todos os caminhos são seguidos ao mesmo tempo e cada letra é lida uma vez: na lista inteira, uma expressão sobre o nome leva de 3 a 8 ms, e uma sobre o caminho, de 19 a 36. O preço é não haver referência para trás (`\1`) nem olhar em volta (`(?=`), que não cabem nesse jeito de procurar. Uma expressão feita para gastar demais não acha nada.

## Pelo lugar e pelo que há dentro

`contém:*.rs` acha as pastas que têm um arquivo desses, `vazia:` as que não têm nada, `quantositens:>1000` as cheias demais, `dentro:c:\fotos` só o que está direto numa pasta e `comprimento-do-caminho:>259` os caminhos que muitos programas não conseguem abrir. Nada disso fica guardado no índice. Quando uma busca pede, o serviço dá uma volta pelas pastas, conta e joga fora no fim, o que leva de 4 a 16 ms na lista inteira. Guardar as contas prontas custaria memória o tempo todo por uma pergunta que quase nunca é feita.

A mesma volta responde sobre o que há em volta de qualquer item. `irmão:package.json` acha o que tem um desses ao lado, `descendente:*.psd` as pastas que têm um em qualquer nível, `pai:<data:hoje>` o que está numa pasta mexida hoje e `ancestral:<…>` o mesmo com todas as de cima. Outra palavra pode vir grudada para dizer o que olhar no parente, e é assim que `parent-size:`, `child-dm:`, `ancestor-name:` e as outras do Everything valem aqui, sem uma lista de cada uma: `pai-tamanho:>1gb` é o mesmo que `pai:<tamanho:>1gb>`.

`imagem:`, `vídeo:`, `documento:` e as outras são os filtros da barra escritos no texto, e por isso cabem num favorito, num grupo ou depois de um `!`. A lista completa, com os nomes em inglês do Everything, está em [docs/busca.md](busca.md), e um teste confere que ela não esqueceu nenhuma palavra.

## Arquivos repetidos

![Os arquivos da pasta de demonstração que têm uma cópia em outra pasta](janela-repetidos.png)

`repetidos:` deixa na lista só os arquivos que têm outro com o mesmo nome e o mesmo tamanho. Ele vale dentro do resto da busca: `repetidos: ext:jpg` compara só as fotos, e `repetidos: downloads\` só o que está em Downloads. O menu Pesquisar liga e desliga o termo. Com `repetidos:nome` basta o nome ser igual, e dá para escolher outras coisas: `repetidos:tamanho;ext` acha cópias que mudaram de nome. Só pelo tamanho também vale, mas quase todo arquivo pequeno tem outro do mesmo tamanho. O `dupe:` do Everything e as variações dele funcionam e, como lá, sozinho ele olha só o nome.

`únicos:` é o contrário, os que não têm outro igual, e `distintos:` deixa um de cada. Junto de `repetidos:`, `cópias:>2` pede os grupos com mais de dois iguais, `cópia-em:d:\backup` os que têm um dos iguais ali e `porgrupo:1` mostra só um de cada grupo. Um arquivo só é comparado com o que o resto da busca acha, então as duas pastas precisam estar nela: `<downloads\|d:\backup\> cópia-em:d:\backup`.

O Snout compara nome e tamanho e não abre os arquivos, então dois repetidos quase sempre são cópias, mas isso não é garantia. Vale olhar antes de apagar.

## Tamanho e data

![A lista só com os arquivos de mais de 50 MB da pasta de demonstração](janela-tamanho.png)

`tamanho:>1gb` e `data:hoje` são termos como os outros: dá para juntar com pedaços do nome, com um disco ou com um filtro. O menu Pesquisar traz os mais comuns prontos e escreve o termo no campo, em vez de guardar um filtro escondido. O que está limitando a lista fica à vista, e apagar o texto desfaz.

As palavras valem em português e em inglês, com o Windows em qualquer idioma, e são as mesmas do Everything onde ele já tem uma. O dia e o mês são lidos na ordem em que a pessoa os vê na lista. Como o serviço roda em outra conta e não sabe qual é, a janela manda isso junto com a busca. Quando o dia vira, uma lista que fala de datas é refeita, mesmo com o disco parado. Uma que conta horas ou minutos se refaz a cada 10 segundos.

São quatro datas: `data:` é a de modificação, `criação:` a de criação, `acesso:` a do último acesso e `mudou:` a de quando o Snout viu o item ser criado, renomeado, movido ou alterado. Um dia pode levar a hora junto, como em `data:2026-12-28T14:30` ou `data:9:00..10:30`, e `mudou:2horas` conta de agora para trás. `7dias` são dias inteiros, com o de hoje, e `last7days` conta até o segundo, como no Everything. O submenu "Outras datas e atributos", em Pesquisar, traz as mais comuns.

A do último acesso merece desconfiança. O Windows a desliga em muitos computadores e, onde ela vale, o NTFS só a grava se a anterior tiver mais de uma hora. Ele também não anota no diário que um arquivo foi lido, então o índice fica com a data que viu na última vez em que o arquivo mudou ou em que o disco foi lido inteiro.

`atributos:oculto` ou `atributos:h` acha pelos atributos do arquivo, com as letras que o Explorer mostra. Eles também são uma coluna.

Um valor sozinho vale o arredondado: `tamanho:10mb` acha de 9,5 a 10,5 MB. Se o termo não fizer sentido, a lista fica vazia e diz qual foi. Ignorar o erro mostraria arquivos que a pessoa pediu para não ver.

O tamanho de uma pasta é a soma do que há nela, então `tamanho:>1gb` traz também as pastas grandes. `arquivo:` deixa só os arquivos.

## Mudanças recentes

Ctrl+J, ou o fim do menu Pesquisar, abre uma lista do que foi criado, renomeado, movido, mandado para a Lixeira ou apagado, do mais novo para o mais antigo. O campo procura no nome e na pasta, de agora e de antes, e `!palavra` tira o que tiver a palavra. Enter mostra o item na pasta dele ou, se ele não existe mais, só a pasta.

O Snout não guarda esse passado. O NTFS já o anota no diário, e o serviço lê os últimos 16 MB de cada um na hora em que alguém abre a lista, o que leva uns 70 ms aqui e não deixa nada na memória. Quanto tempo isso cobre depende do movimento do disco, e uma compilação grande enche tudo em pouco tempo. Discos sem diário e pastas de rede ficam de fora. No Linux não há diário, e [quem anota é o serviço](linux.md#o-que-mudou-por-último).

O diário anota muito mais do que interessa. Um arquivo que durou menos de um minuto não aparece, nem a troca que os programas fazem ao salvar, gravando ao lado e pondo o novo no lugar do original. As pastas do Windows e dos programas, com o AppData, só entram marcando a caixa.

Um arquivo apagado não tem mais permissões que digam quem podia vê-lo, então quem responde por ele é a pasta em que estava. Só aparece o que aconteceu numa pasta que ainda existe e que o Windows deixa aquela pessoa abrir. De um arquivo que saiu de uma pasta aberta para uma fechada, ela só fica sabendo que ele não está mais lá.

## Texto dentro dos arquivos

`conteúdo:"nota fiscal"` procura o texto dentro dos arquivos, e o comando fica no menu Pesquisar. Ele não tem índice: cada arquivo que o resto da busca achou é aberto e lido na hora, então `ext:pdf;docx conteúdo:"nota fiscal"` termina muito antes do que o termo sozinho. O rodapé mostra quantos já foram lidos, os achados entram na lista conforme aparecem, e mudar o texto interrompe a leitura. Maiúsculas e acentos não fazem diferença, a não ser que a busca peça: os [jeitos de comparar](#como-um-termo-é-comparado) e as expressões regulares valem também aqui, com `^` e `$` no começo e no fim de cada linha.

Um termo desses pode estar num grupo ou depois de um `!`, e o `|` junta dois deles. O que não tem resposta é misturar os dois lados num ponto em que nenhum responde sozinho, como em `foto|conteúdo:multa`: o serviço sabe quais têm foto no nome, a janela só leria os que ele achou, e os outros ficariam de fora sem ninguém saber. Nesses casos a lista fica vazia e diz por quê. As combinações que valem estão em [docs/busca.md](busca.md#o-que-há-dentro-dos-arquivos).

O serviço nunca abre um arquivo, porque ele roda como SYSTEM e mostraria a uma pessoa o que é de outra. Quem lê é um processo à parte com a permissão de quem buscou, que termina junto com a leitura. Assim a janela fica nos mesmos 4,5 MB depois de uma busca dessas. Ele conta à janela só as posições que ficam, e ela as repassa ao serviço, que trata o resultado como qualquer outra lista.

Texto puro é reconhecido em UTF-8, UTF-16 e na codificação antiga do Windows. Documentos do Word, do Excel, do PowerPoint e do LibreOffice são abertos pelo próprio Snout. PDF, RTF, e-mails e os formatos antigos do Office passam pelos leitores que o Windows tem instalados, os mesmos da pesquisa do Explorer. Como alguns vêm de outros programas, eles trabalham num segundo processo, sem permissão de gravar nem de abrir outro programa e com limite de tempo e de memória. Um leitor que trava perde só aquele arquivo, e o rodapé diz quantos não puderam ser lidos. O que está só na nuvem não é baixado. No Linux [quem lê cada formato é outro](linux.md#o-que-há-dentro-dos-arquivos).

## O que o arquivo diz de si

`largura:>1920`, `duração:>10min`, `artista:caetano`, `câmera:canon` e `tirada:2024` olham o que há gravado dentro de fotos, músicas, vídeos e documentos, e `sha256:` acha o arquivo que tem aquela soma. Os nomes mais comuns têm uma palavra própria nos dois idiomas, e `prop:System.Author:ana` alcança qualquer outro que o Windows conheça. "Mais colunas…", no fim do menu das colunas, põe qualquer um deles na lista, menos o que já é uma coluna de sempre, como a data de criação. Clicar no título da coluna nova ordena por ela, e quem não tem a propriedade fica no fim nos dois sentidos.

O índice não guarda nada disso, porque multiplicaria a memória para servir a poucos arquivos. Os valores são lidos na hora, com o sistema de propriedades do Windows, só para as linhas que estão na tela ou para o que o resto da busca já achou. Os leitores são os mesmos do Explorer, alguns instalados por outros programas, então quem os usa é o mesmo processo preso da busca no conteúdo. Ele termina três segundos depois de a lista parar de rolar, e a janela guarda só o texto das últimas 600 linhas. Sem nenhuma coluna dessas, nada disso existe.

As somas CRC-32, MD5, SHA-1 e SHA-256 precisam ler o arquivo inteiro. Por isso só são calculadas quando a coluna está na lista ou quando a busca pede, e numa busca ficam por último, depois de tudo o que decide mais depressa. As contas são as do próprio Windows, fora o CRC-32, que ele não oferece.

## Ver sem abrir

![O painel ao lado da lista, com a foto selecionada](janela-painel.png)

Ctrl+Shift+P, ou o menu Exibir, abre um painel ao lado da lista com o arquivo selecionado: fotos, um quadro do vídeo, o começo de um texto ou de um código e as páginas de um PDF, que passam com a roda do mouse. A borda do painel muda a largura dele. O texto pode ser marcado e copiado, e só os primeiros 64 KB aparecem.

As imagens vêm do mesmo lugar das miniaturas. O PDF usa o leitor que já vem no Windows, num processo que desenha uma página e termina, porque dentro da janela ele deixaria uns 75 MB para trás. Com o painel aberto a janela fica entre 5 e 7 MB. O que o Windows não sabe desenhar aparece com o ícone e os dados do arquivo, e um documento do Word só tem visualização com o Office instalado. Um arquivo que está só na nuvem não é baixado para isso.

## Painel de pastas

Ctrl+B, ou o menu Exibir, abre à esquerda a árvore dos discos e das pastas de rede. Escolher uma pasta escreve o caminho dela no campo, com uma barra no fim, e a busca passa a valer só ali dentro. O que já estava escrito continua, e a pasta seguinte entra no lugar da anterior. "Todas as pastas", na primeira linha, tira o limite. O caminho também funciona no outro sentido: quem o digita, cola ou abre num favorito vê a árvore se abrir até a pasta.

As setas andam pelas pastas, Enter passa para a lista, e começar a digitar volta para o campo. Um nível só é lido quando se abre, e é esquecido quando se fecha, então abrir de novo mostra o que há no disco naquela hora. Quem lê é a própria janela, com as permissões de quem está usando, e um disco lento não a deixa parada. As pastas que o Windows esconde de todos e as que só apontam para outro lugar ficam de fora. Numa janela estreita demais para a árvore, a lista e a visualização, quem sai é a árvore, e o limite continua escrito no campo.

O controle é o do Windows, criado quando o painel abre e desfeito quando fecha. Com a árvore aberta até uma pasta de dentro do Windows, a janela foi de 4,4 para 4,6 MB.

## Exportar a lista

Ctrl+S guarda o que a busca achou num arquivo: uma planilha CSV, com tudo o que as colunas mostram, até as escondidas, ou um texto com um caminho por linha. Com vários itens selecionados vão só eles. Quem escreve é um processo à parte, em pedaços, então dá para continuar buscando: a lista inteira daqui, com 755 mil itens, deu 113 MB e levou uns 9 segundos na versão de desenvolvimento.

A planilha leva também as colunas de "Mais colunas" que estiverem na tela, com o que a janela mostra em cada uma e as datas no formato da coluna de sempre. Para isso cada arquivo precisa ser aberto, então o rodapé conta quantos já foram e Arquivo › Parar a exportação larga no meio, sem deixar nada para trás nem mexer no arquivo que já existia. O processo à parte guarda antes a lista num temporário, porque o serviço não ficaria com ela por tanto tempo. Fechar a janela não interrompe nada. No texto com um caminho por linha e na lista do Everything elas não têm lugar.

## Listas guardadas

Ctrl+S também guarda a lista como um arquivo `.efu`, o formato de listas do Everything, e Ctrl+O abre um deles, feito aqui ou lá. Serve para saber o que há num HD externo que está na gaveta, ou para comparar uma pasta com o que ela era no mês passado.

A lista abre numa janela só dela, com o nome do arquivo no título e no campo de busca e a data em que foi guardada no rodapé, para não ser confundida com o disco. Ali funcionam a busca, os filtros, as ordens e a seleção de sempre, e nada muda sozinho: o que for renomeado ou apagado continua aparecendo como estava. A criação e os atributos vêm junto, então `criação:2024` e `atributos:oculto` também respondem. As pastas fora da busca e as de rede não valem para ela, e o que fala do computador inteiro fica apagado nos menus dessa janela: Opções, Mudanças recentes, Discos na busca, a busca pelo navegador e o painel de pastas.

Quem lê o arquivo e responde às buscas é o `snout-cli`, chamado por essa janela, com o mesmo motor do serviço e um canal em que só a pessoa entra. O serviço não abre arquivo de ninguém, e a memória da lista vai embora quando a janela fecha.

## Pelo navegador

"Busca pelo navegador", em Opções ou em Arquivo > Fora da janela, faz o Snout responder também em `http://127.0.0.1:8321/`, com a mesma busca, os filtros e a ordem por coluna. Vem desligada. Serve para procurar um arquivo do computador pelo celular, ou para outro programa fazer perguntas: com `&json=1` no endereço a resposta vem em JSON, com os nomes que o servidor do Everything usa (`search`, `offset`, `count`, `sort`, `ascending`, e `case`, `diacritics`, `wholeword`, `path` e `regex` para o jeito de comparar).

Só saem nomes, pastas, tamanhos e datas. As mudanças recentes e os discos não têm página. Não há como baixar nada, e as buscas que dependem de abrir os arquivos, como `conteúdo:`, são recusadas, porque dizer quais têm uma palavra já seria contar o que há neles. As páginas não têm nenhum programa dentro.

De fábrica só este computador é atendido, e uma página da internet aberta no mesmo navegador não consegue ler a lista. As outras contas dele também não: sem senha, o Snout pergunta ao Windows de quem é o programa que fez o pedido, e só responde aos da própria conta. Mesmo assim, sem senha a resposta nunca traz as pastas de rede, que são só de quem as pôs na busca. Com a senha elas aparecem, para quem a souber. Para atender os outros aparelhos da rede é obrigatório criar uma senha, e o firewall do Windows pergunta uma vez se pode. No registro fica só o resultado de uma conta demorada feita com ela, de onde a senha não volta, e uma senha errada custa um segundo a quem tenta. A conexão não é cifrada: numa rede de outras pessoas alguém poderia ver a senha passar, então isto é para a rede de casa.

Quem atende é um processo na conta da pessoa, de 1,8 MB na versão de desenvolvimento, que só existe com a opção ligada. O serviço, que roda como SYSTEM, não chega perto da rede.

## Histórico

![As últimas buscas, abertas embaixo da seta do campo](janela-historico.png)

A seta no fim do campo, Alt+↓ e o menu Pesquisar mostram as últimas 20 buscas. Escolher uma escreve o texto no campo, e Ctrl+Z traz de volta o que estava lá.

Quando a digitação para um instante, as buscas guardadas que continuam o que está escrito aparecem embaixo do campo. As setas escolhem uma, Enter ou Tab a escrevem, e Esc as dispensa até o campo ser esvaziado. Sem nenhuma escolhida, o Enter abre o primeiro resultado como sempre, e quem digita sem parar nem chega a vê-las. Dá para desligar em Opções ou no menu do histórico.

A lista muda a cada letra, então guardar todo texto encheria o histórico de pedaços de palavra. Entra a busca que levou a abrir, copiar ou mexer em algum item, e a que ficou dois segundos na tela com resultados. Esta segunda só é guardada quando a pessoa passa para outra busca ou fecha a janela, porque uma pausa no meio da palavra também dura dois segundos. Uma busca repetida volta para o começo da lista em vez de aparecer duas vezes.

Só o texto é guardado, sem o filtro da barra nem o que estiver ligado em "Comparar os nomes". Ele fica no registro do Windows, em `HKCU\Software\Snout`, na conta de quem buscou e sem criptografia. No mesmo menu dá para limpar tudo ou parar de guardar, e parar não apaga o que já estava lá. Desinstalar apaga o histórico de quem desinstalou.

## O que já foi aberto

O Snout conta quantas vezes cada item foi aberto por ele, e quando foi a última. "Aberturas" e "Aberto em" ficam em "Mais colunas…", e clicar no título de uma delas traz para cima o que mais se usa. Na busca, `aberturas:>3` e `aberto:hoje`. Só conta o que foi aberto pelo Snout, porque o que se abre pelo Explorer ou por outro programa ele não vê.

A conta fica no registro de cada pessoa, e não no índice, que é do computador inteiro. Ela guarda até 5 mil itens e, quando enche, solta os que ficaram mais tempo sem abrir. Renomear pelo Snout leva a conta junto. No menu Pesquisar, em Histórico, dá para zerar ou parar de contar, e desinstalar apaga tudo.

## Favoritos

![O menu dos favoritos aberto, com a busca atual marcada e a estrela cheia no campo](janela-favoritos.png)

A estrela do campo, Ctrl+D ou o menu Favoritos guardam a busca atual, e o mesmo gesto tira. Estrela cheia quer dizer que ela já está guardada. Diferente do histórico, o filtro da barra vai junto: "praia" em Imagens e "praia" em Tudo são dois favoritos, e dá para guardar só um filtro.

![A tela de organizar, com um favorito que ganhou nome e o campo para trocá-lo](janela-organizar.png)

"Organizar favoritos", no mesmo menu ou com Ctrl+Shift+D, dá um nome a cada um e muda a ordem. Sem nome, o menu mostra a própria busca. Tudo vale na hora, sem botão de confirmar, e o nome é guardado enquanto se escreve. Quem tira um favorito sem querer e o guarda de novo em seguida recebe de volta o nome e o lugar que ele tinha.

O botão "Pasta…" da mesma tela põe o favorito numa pasta, que vira um submenu no menu Favoritos. A pasta existe enquanto houver algum favorito nela. Mudar o nome dela, subir ou descer vale para todos de uma vez, e tirá-la só solta os favoritos. Uma versão do Snout de antes das pastas não mostra os que estão numa, mas também não os apaga.

Nada sai dessa lista sozinho. São até 30, e com ela cheia o Snout avisa em vez de esquecer o mais antigo. Se o registro não puder ser lido, ele mostra o erro e não grava por cima.

Eles ficam no mesmo lugar do histórico e também são apagados ao desinstalar.

## Opções

![A tela de opções na parte das pastas, com duas fora da busca e duas de rede](janela-opcoes.png)

Ctrl+P ou o menu Arquivo abrem as opções, divididas em partes para a tela não virar uma parede de caixas. Não há botão de salvar: cada mudança vale na hora, e a busca atrás da tela já mostra o efeito. Quase tudo o que está ali também está em algum menu; o atalho global, as pastas fora da busca e as pastas de rede só ficam ali.

Uma combinação de teclas abre o Snout de qualquer lugar. O Windows já oferece isso nos atalhos do menu Iniciar, sem gastar memória, mas quem atende a tecla é o Explorer, e nas seis vezes em que medi ele levou três segundos para abrir o programa. Por isso quem escolhe uma combinação fica com um processo de cerca de 1,5 MB esperando por ela, que começa junto com o Windows, e a janela aparece em cerca de 60 ms. Quem não escolhe não fica com processo nenhum. O Snout recusa uma combinação que já tem dono e as que o teclado usa para escrever: no brasileiro, Ctrl+Alt+Q é a barra.

As pastas fora da busca somem dos resultados com tudo o que há dentro, só para quem as escolheu. O índice é de todos os usuários do computador e continua inteiro, então isto serve para limpar a lista e não para economizar memória: cada busca leva cerca de 1 ms a mais. O rodapé diz quantas pastas estão de fora, porque sem esse aviso um arquivo dentro delas pareceria não existir.

As pastas de rede entram na busca por aqui, até dez, pela letra de uma unidade mapeada ou pelo nome do servidor. O serviço não tem como lê-las, porque quem tem a permissão é a conta de quem está usando o computador. Então é a janela que lê cada uma e manda a lista para ele: ao abrir, a cada minuto enquanto está à vista e logo depois de mexer num arquivo. Os nomes só aparecem para quem pôs a pasta. Se o servidor estiver desligado, continua valendo a última leitura.

O botão "Discos…", que também é uma linha do menu Arquivo, mostra cada disco e como ele está: na busca, sendo lido, fechado para o serviço ou de fora. Dali se tira um disco inteiro do índice, se põe de volta e se manda ler todos de novo. Isso é diferente das pastas fora da busca: o índice é um só, então o que muda ali muda para todos, e fica menor de verdade. Tirar o D: daqui levou o arquivo de 24 para 15 MB. Por isso só um administrador pode. A janela não é um, então ela abre o `snout-service` pedindo a confirmação do Windows, e quem confere é o serviço, que recusa o pedido de qualquer outro programa. Um disco de fora continua de fora depois de desligado e ligado de novo, porque o que fica guardado é o número que ele ganhou ao ser formatado, e não a letra. O último não sai. Enquanto os discos são lidos de novo a busca segue com o índice de antes, e cada um troca quando fica pronto. O que se perde é a data da última mudança, que recomeça vazia.

O seletor de pastas é o do Windows, aberto num processo só para ele, o mesmo de "Copiar para". Dentro da janela, ele deixava 5 MB para trás até ela fechar.

## Ícone perto do relógio

Vem desligado, e se liga em Opções ou em Exibir > Janela. Um clique nele traz a janela, e o botão direito também abre outra, abre as opções ou sai de tudo. Quem mostra o ícone é o mesmo processo que espera a combinação de teclas, para não haver dois, e ele começa com o Windows. Só com o ícone são 1,8 MB, contra 1,5 só com a combinação. Sair tira o ícone até a próxima vez que o Snout for aberto. O Windows 11 costuma pôr os ícones novos na setinha ao lado do relógio, e basta arrastá-lo para fora.

Fechar a janela continua encerrando o processo dela, e o ícone fica. Quem prefere encontrá-la como estava, com as abas e a busca, liga "Fechar guarda a janela no ícone": o X só esconde a última janela, que para de acompanhar os discos mas continua ocupando os 4,4 MB. Arquivo > Sair fecha de verdade.

## Atalhos de teclado

Qualquer comando dos menus pode ter a tecla que a pessoa quiser, inclusive os que não vêm com nenhuma. A tela abre por Opções ou pelo menu Ajuda, acha um comando pelo nome ou pelo menu em que ele fica, e a mudança vale na hora em todas as janelas. Os menus e a ajuda passam a mostrar a tecla nova.

Se a tecla já é de outro comando, a tela diz de qual e pede para apertar de novo, e aí ela troca de dono. Não dá para escolher uma que serve para escrever, como uma letra sozinha ou, no teclado brasileiro, Ctrl+Alt+Q, nem as que a janela usa para andar e editar. "Restaurar" devolve a um comando a tecla de fábrica, mesmo que ela esteja com outro.

Só o que mudou fica guardado. Quem não mudou nada não carrega nada a mais, e quem mudou recebe as novidades das próximas versões sem perder as suas escolhas.

## Vários itens de uma vez

![Três arquivos selecionados na lista, com a soma deles no rodapé](janela-selecao.png)

A seleção funciona como no Explorer: Ctrl e Shift com o clique ou com as setas, um retângulo arrastado, Ctrl+A e inverter seleção. O rodapé passa a mostrar quantos itens estão selecionados e quanto ocupam, e copiar, recortar, levar para outra pasta, excluir, propriedades e o menu do Windows valem para todos, mesmo em pastas diferentes.

A lista muda sozinha quando o disco muda, e a seleção não pode escorregar para o vizinho. A janela guarda só as posições, em trechos, então selecionar setecentos mil itens pesa quase o mesmo que selecionar um. Quem sabe qual arquivo está em cada posição é o serviço, e é ele que leva a seleção de uma lista para a seguinte. Um arquivo renomeado ou movido no mesmo disco continua selecionado, e um apagado sai da seleção em vez de dar o lugar a outro.

Mandar mais de um item para a Lixeira pergunta antes, com os nomes e o tamanho, e abrir muitos de uma vez também. Cada ação aceita até 50 mil itens, e o menu do Windows até mil, porque ele examina um por um.

## Renomear vários

![A tela de renomear, com quatro fotos numeradas na ordem da lista](janela-renomear.png)

F2 com um item troca o nome ali mesmo, na lista. Com vários, abre uma tela com o antes e o depois de cada um, que se refaz enquanto se digita.

O nome novo é um modelo: `praia <001>` numera os itens na ordem da lista, `<data> <nome>` põe a data de modificação na frente, e `<nome:1-8>`, `<nome:-4>` e `<nome:minúsculas>` ficam com um pedaço do nome ou mudam as letras. O botão Inserir mostra as partes que existem. Dá também para só trocar um trecho por outro, com expressão regular se for o caso, e aí `$1` é o que o primeiro grupo achou. A extensão fica como está, a não ser que o modelo diga `<ext>` ou que a troca seja pedida nela também.

O botão só acende quando todos os nomes valem. Um nome que o Windows não aceita, que já existe na pasta ou que ficaria igual ao de outro escolhido ganha um aviso, e a linha de baixo diz qual é o problema. Trocar `a` por `b` e `b` por `a` funciona: um deles passa por um nome provisório.

Quem troca é o Explorer, numa operação só, então um Ctrl+Z lá desfaz tudo de uma vez. Se um item não puder mudar, porque está aberto em outro programa, por exemplo, os que já tinham mudado voltam ao nome de antes. São até 5 mil itens de cada vez.

Nenhum arquivo é substituído. O nome pode ser ocupado depois de a tela conferir, e o Explorer, mandado não perguntar nada, poria um por cima do outro. Por isso a troca pede um nome livre em caso de choque: se o que ficou não é o pedido, ela para ali, devolve todos e diz em qual parou.

## No terminal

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

## No Explorer

Em Opções, ou em Arquivo > Fora da janela, dá para pôr uma linha "Pesquisar aqui com o Snout" no botão direito das pastas, dos discos e do espaço vazio dentro de uma pasta. Ela vem desligada, vale só para quem ligou e sai junto com o Snout. No Windows 11 ela fica em "Mostrar mais opções", porque o menu curto só aceita programas instalados de outro jeito.

É só um registro que o Explorer lê ao montar o menu, sem nada do Snout carregado dentro dele.

## Miniaturas

![As fotos da pasta de demonstração em grade, com as miniaturas](janela-grade.png)

O menu Exibir troca a lista por uma grade, com miniaturas em três tamanhos, e Ctrl com a roda do mouse passa de um para o outro depois do maior [tamanho de texto](#tamanho-do-texto). É o mesmo controle do Windows em outro modo, então as teclas, a seleção, os menus e renomear funcionam igual. Parar o mouse em cima de um item mostra o nome inteiro, a pasta, o tamanho e a data.

Quem faz as miniaturas é o Windows, no mesmo cache que o Explorer usa, e a janela pede só as do que está na tela. Ficam guardadas essas e mais algumas vizinhas. As outras são apagadas conforme a lista anda, e voltar para a lista solta todas. De um arquivo do OneDrive que ainda não foi baixado aparece só o que já estiver no cache, porque rolar a lista não pode baixar uma pasta inteira.

Os ícones de programas e atalhos saem direto dos arquivos. Pedir ao Explorer seria mais curto, mas ele guarda cada um dentro da janela e não solta mais: rolar 377 atalhos levava a memória dela de 5 para 30 MB. Do jeito atual são 7.

## Tamanho do texto

Ctrl com a roda do mouse, Ctrl++ e Ctrl+- mudam o texto da lista, de 80% a 200% do tamanho que ele tem no Windows, e Ctrl+0 volta ao normal. As linhas e as colunas de tamanho, tipo e data acompanham, e o que estava na tela continua nela. Depois do maior tamanho, a roda passa para as miniaturas, e girando de volta a lista reaparece como estava. O tamanho fica guardado e vale para todas as janelas.

## O que aparece e o que o clique faz

Algumas coisas são gosto de cada um e ficam em Exibir e em Opções. A barra de menus, a de filtros e o rodapé podem sair da frente. Sem a barra, o Alt mostra os menus enquanto a pessoa os usa, e sem o rodapé os avisos de atalho criado e de lista exportada ainda aparecem por alguns segundos. F11 usa a tela inteira e, apertado de novo, põe a janela onde ela estava.

Na lista dá para alternar o fundo das linhas, abrir com um clique só, fazer o duplo clique na coluna da pasta abrir a pasta em vez do arquivo e escolher se a coluna do tamanho mostra bytes, KB, MB ou a unidade que ficar mais curta. Quem prefere começar com a tela limpa pode deixar a lista vazia até escrever alguma coisa, e limpar a busca ao minimizar ou ao guardar a janela no ícone. Um Ctrl+Z ainda a traz de volta.

Nada disso muda para quem não escolher, e nada é carregado a mais.

## Abas e janelas

![Três abas, cada uma com a sua busca e o seu filtro](janela-abas.png)

Ctrl+T abre uma aba, e cada uma tem a sua busca, o seu filtro, o seu [jeito de comparar](#como-um-termo-é-comparado), a sua ordem, a rolagem e o que estava selecionado. Ctrl+Tab passa para a próxima, o botão do meio do mouse ou Ctrl+W fecha, e Ctrl+Shift+T traz de volta a última fechada, até dez. Com uma aba só a tira não aparece, e ninguém perde uma linha da lista por causa dela.

Só a aba da frente tem lista. As outras guardam o texto e pouco mais, e a busca é refeita na volta, em milissegundos: vinte abas somaram 0,5 MB. A seleção volta se os itens ainda forem os mesmos e não passarem de mil, ou se for a lista inteira.

Ctrl+N abre outra janela, com a busca vazia e o jeito da que estava na frente, e cada uma tem a sua busca, o seu filtro e a sua ordem. O título traz a busca, para dar para saber qual é qual na barra de tarefas. Todas ficam no mesmo processo: medido aqui, a segunda somou 0,2 MB, e num processo só dela somaria outros 4,4. O que se muda em Opções, nos favoritos ou no tema vale para todas na hora. Quem prefere abrir uma janela nova por fora, num atalho por exemplo, usa `snout.exe --new`.

## O visual

As cores são grafite e âmbar. O âmbar cheio marca só onde a pessoa está e o que ela escolheu, e o trecho buscado aparece grifado no nome e na pasta num tom mais fraco, porque se repete em todas as linhas. As medidas, os cantos, as cores e o porquê de cada regra estão em [docs/design.md](design.md). Elas valem para todas as telas e para o instalador. Nos menus só a pintura é nossa: o texto, o teclado e os submenus continuam com o Windows, e o "Mais opções do Windows" fica inteiro com ele, porque o conteúdo é de outros programas. O tema acompanha o do Windows ou fica sempre no claro ou no escuro, conforme o que se escolhe em Opções ou em Exibir > Tema, e no alto contraste valem as cores que a pessoa escolheu lá. Nesse modo os menus são desenhados pelo próprio Windows e ficam sem ícones. A janela principal, a grade, a ajuda, as opções, a tela de organizar favoritos, os avisos, o instalador e o menu Editar foram conferidos com ele ligado, no tema Aquático, inclusive ligando e desligando com o Snout aberto. Os textos ficam em português quando o Windows está em português e em inglês nos demais.

![A mesma busca com o Windows no tema claro](janela-clara.png)

A lista continua sendo o controle do Windows, que cuida do teclado, da rolagem e dos leitores de tela. Só o desenho das linhas é nosso, porque o dele não tem tema escuro nem sabe grifar um pedaço do texto.

A logo é um focinho de gato em quatro formas e três cores, sem degradê nem textura. A versão anterior tinha pelo, listras e sombra, e dizia coisa demais para um ícone. Quem desenha é o VectorCraft, comandado por um script, o `assets/logo.ps1`: mudar uma cor é mudar uma linha e rodar de novo. O original é o `assets/snout.svg`. De 16 a 32 pixels o desenho é refeito para cair em pixels inteiros, e em 16 e 20 ele perde os bigodes, que ali se embolariam com o nariz.
