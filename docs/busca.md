# A linguagem de busca

Tudo o que o campo de busca entende. Os exemplos mais comuns estão no F1, e o porquê das escolhas, em [O que o Snout faz](recursos.md).

As palavras com `:` são as do Everything, e cada uma tem também um nome em português. As duas valem com o Windows em qualquer idioma, com ou sem acento, em maiúsculas ou não, e com um hífen no meio se a pessoa preferir: `child-count:` é o mesmo que `childcount:`. Se um termo não fizer sentido, a lista fica vazia e diz qual foi.

## Juntar termos

| Escrevendo | Acha |
|---|---|
| `foto praia` | o que atende aos dois, em qualquer ordem |
| `foto\|vídeo` | um ou outro. Ele junta antes do espaço: `praia foto\|vídeo` pede praia, e mais um dos dois |
| `!backup` | o que não tem isso. Só vale no começo do termo ou de um grupo |
| `<foto praia>\|vídeo` | vários termos no lugar de um. Um grupo pode ter outros dentro |
| `(foto praia)\|vídeo` | o mesmo, quando os parênteses não podem ser do nome: com um `\|` dentro, ou com mais de uma palavra e um `!` ou `\|` fora |
| `"nota fiscal"` | o trecho como está. Entre aspas nenhum sinal vale |

## Nomes e caminhos

| Escrevendo | Acha |
|---|---|
| `*.jpg` | o nome inteiro, com `*` no lugar de qualquer coisa e `?` no de uma letra |
| `fotos\praia` | um pedaço do caminho. Um termo com `\` ou `:` olha as pastas também |
| `c:\projetos\*.toml` | só o que está direto na pasta, porque o `*` não passa de uma barra |
| `c:\projetos\**\*.toml` | o que está em qualquer nível abaixo dela |
| `d: contrato`, `\\servidor\ contrato` | só nesse disco, ou só nas pastas de rede desse servidor |
| `ext:pdf;docx`, `extensão:doc*` | arquivos com uma dessas extensões. Também `extension:` |
| `nomes:"notas.txt\|tarefas.txt"` | o nome inteiro, entre vários. Também `lista:` e `filelist:` |
| `comprimento:>100` | quantas letras o nome tem, contando a extensão. Também `len:`, `namelen:`, `namelength:`, `filenamelen:` e `filenamelength:` |
| `regex:^img_\d+` | uma expressão regular, até o próximo espaço. Também `expressão:` |

## Como um termo é comparado

Estas palavras vêm antes do que se procura, se juntam (`arquivo:maiusculas:Foto`) e valem para um grupo inteiro (`palavra:<rio mar>`). Com `no` ou `sem` na frente, desligam o que estiver ligado no menu "Comparar os nomes".

| Escrevendo | Compara |
|---|---|
| `maiúsculas:Foto` | com as maiúsculas como estão. Também `case:` e `matchcase:` |
| `acentos:avó` | com os acentos como estão. Também `diacritics:` e `matchdiacritics:` |
| `ascii:É` | cada letra como está, menos as maiúsculas de A a Z |
| `palavra:rio` | só palavras inteiras. Também `ww:`, `wholeword:` e `wholewords:` |
| `prefixo:foto`, `sufixo:foto` | com o começo ou o fim de uma palavra. Também `prefix:` e `suffix:` |
| `começa:nota`, `termina:.txt` | com o começo ou o fim do nome. Também `comecacom:`, `startwith:`, `startswith:`, `terminacom:`, `endwith:` e `endswith:` |
| `exato:notas.txt` | com o nome inteiro. Também `nomeinteiro:`, `wfn:`, `wholefilename:` e `exact:` |
| `caminho:fotos` | com o caminho inteiro. Também `path:` e `matchpath:`; `nopath:` olha só o nome |

## Tipo

Sozinhas elas deixam só os itens daquele tipo, e grudadas num termo valem para ele: `imagem:praia`, `pasta:tamanho:>1gb`.

| Escrevendo | Acha |
|---|---|
| `arquivo:`, `pasta:` | só um dos dois. Também `arquivos:`, `file:`, `files:`, `pastas:`, `folder:` e `folders:` |
| `imagem:`, `foto:` | imagens. Também `pic:` e `picture:` |
| `vídeo:`, `áudio:` | vídeos e sons. São as mesmas palavras em inglês |
| `documento:` | documentos. Também `doc:` e `document:` |
| `compactado:` | arquivos compactados. Também `zip:` e `compressed:` |
| `programa:` | programas. Também `exe:` e `program:` |
| `código:` | código. Também `code:` |
| `tipo:"imagem jpg"` | o que a coluna Tipo mostra, em qualquer um dos dois idiomas. Também `type:` |

## Tamanho e atributos

Um tamanho pode vir com `>`, `>=`, `<`, `<=`, `=` ou `!=`, ser uma faixa (`1mb..5mb`, com um dos lados vazio se for o caso) ou uma lista em que basta um servir (`tamanho:0;>1gb`).

| Escrevendo | Acha |
|---|---|
| `tamanho:>1gb` | pelo tamanho, em `b`, `kb`, `mb`, `gb` ou `tb`. Uma pasta tem o do que há dentro dela. Também `size:` |
| `tamanho:grande` | as faixas do Explorer: `vazio`, `minúsculo` até 10 KB, `pequeno` até 100 KB, `médio` até 1 MB, `grande` até 16 MB, `enorme` até 128 MB e `gigantesco`. Em inglês, `empty`, `tiny`, `small`, `medium`, `large`, `huge` e `gigantic` |
| `atributos:h` | pelas letras que o Explorer mostra: `r` somente leitura, `h` oculto, `s` do sistema, `a` a copiar, `c` comprimido, `e` criptografado, `l` link, `t` temporário, `o` offline, `i` fora da busca do Windows, `p` esparso ou sempre neste dispositivo, `u` só na nuvem quando não estiver em uso, `m` a baixar da nuvem, `v` e `x` do ReFS, `d` pasta e `n` nenhum. Também `atributo:`, `attrib:`, `attribs:`, `attr:`, `attribute:` e `attributes:` |
| `atributos:rh`, `atributos:r!h`, `atributos:r;h` | as duas, uma sem a outra ou qualquer uma delas |
| `atributos:oculto`, `atributos:0x22` | o mesmo por extenso, em português ou em inglês, ou com o número do Windows |

## Datas

Aceitam `>`, `<`, faixas e listas como o tamanho. A data de criação e a do último acesso são as do disco. A da última mudança é de quando o Snout viu o item ser criado, renomeado, movido ou alterado, e quem não mudou desde que o índice foi feito não tem nenhuma.

| Escrevendo | Acha |
|---|---|
| `data:hoje` | pela data de modificação. Também `date:`, `dm:`, `datemodified:`, `modificado:` e `modificação:` |
| `criação:ontem` | pela de criação. Também `criado:`, `created:`, `dc:` e `datecreated:` |
| `acesso:>2024` | pela do último acesso. Também `acessado:`, `accessed:`, `da:` e `dateaccessed:` |
| `mudou:1hora` | pela última mudança vista. Também `mudança:`, `changed:`, `rc:`, `recentchange:`, `recentlychanged:` e `daterecentlychanged:` |

O que pode vir depois delas:

| Escrevendo | Quer dizer |
|---|---|
| `data:2024`, `data:06/2024`, `data:15/06/2024`, `data:15/06` | um ano, um mês ou um dia, na ordem da região. Também `2024-06-15`, `20240615`, `junho/2024` e `jun2024` |
| `data:2026-12-28T14:30`, `data:ontemT9` | uma hora, um minuto ou um segundo de um dia. Sem o dia, como em `data:9:00..10:30`, é o de hoje |
| `data:hoje`, `data:ontem`, `data:segunda`, `data:dezembro` | o dia, o dia da semana ou o mês mais recente com esse nome |
| `data:semana`, `data:estemês`, `data:thisyear` | a semana, o mês ou o ano em que se está |
| `data:semanapassada`, `data:anopassado`, `data:prev2months` | os que vieram antes deste |
| `data:mtd`, `data:ytd` | do começo do mês, ou do ano, até hoje |
| `data:7dias`, `data:2semanas`, `data:3meses` | dias inteiros, contando com o de hoje |
| `data:2horas`, `data:30min`, `data:45seg` | contando de agora para trás, e a lista se refaz conforme o tempo passa |
| `data:last7days`, `data:últimas2horas`, `data:últimasemana` | também de agora para trás, até o segundo, como no Everything. Com `next` ou `próximas`, para a frente |
| `mudou:desconhecida`, `mudou:!desconhecida` | os que não têm data e os que têm. Em inglês é `unknown` |

## Lugar

| Escrevendo | Acha |
|---|---|
| `dentro:c:\fotos` | o que está direto na pasta, sem o que há nas de dentro. Também `napasta:`, `semsubpastas:`, `pai:`, `parent:`, `parentfullpath:`, `infolder:` e `nosubfolders:` |
| `abaixo:c:\fotos`, `abaixo:fotos` | tudo o que há abaixo da pasta, em qualquer nível. Sem o caminho, vale para toda pasta com esse nome inteiro. Também `ancestral:` e `ancestor:` |
| `comprimento-do-caminho:>259` | quantas letras o caminho inteiro tem, com o nome. Os que passam de 259 são os que muitos programas não conseguem abrir. Também `full-path-len:`, `full-path-length:`, `path-and-name-len:`, `path-and-name-length:`, `path-name-len:` e `path-name-length:` |
| `profundidade:1` | quantas pastas há acima do item: 0 é o próprio disco. Também `nivel:`, `depth:`, `parents:` e `parentcount:` |
| `raiz:` | os discos. Também `root:` |

## O que há em volta de um item

Estas palavras olham os parentes de um item: os filhos e os descendentes de uma pasta, o pai e os ancestrais de qualquer coisa e os irmãos, que são o que está na mesma pasta. O termo ou o grupo que vem depois diz o que o parente precisa ser. Cabem quatro numa busca.

| Escrevendo | Acha |
|---|---|
| `contém:*.rs` | as pastas que têm, direto nelas, algo que atenda ao termo ou ao grupo seguinte, como em `contém:<foto !*.tmp>`. Também `filho:`, `child:` e `childname:` |
| `descendente:*.rs` | as que têm isso em qualquer nível. Também `descendant:` |
| `irmão:package.json` | o que tem isso ao lado, na mesma pasta. O próprio item não conta. Também `sibling:` |
| `pai:<tamanho:>1gb>` | o que está direto numa pasta que atenda ao grupo. Também `parent:<…>` e `dentro:<…>`. Sem o grupo, elas esperam o nome inteiro ou o caminho |
| `ancestral:<data:hoje>` | o que está em qualquer nível abaixo de uma dessas. Também `ancestor:<…>` e `abaixo:<…>` |

Grudada numa delas, outra palavra diz o que olhar no parente, com ou sem hífen: `pai-tamanho:>1gb`, `filho-data:hoje`, `irmão-arquivo:foto`, `pai-nome:foto`. É assim que valem as do Everything, como `parent-size:`, `child-dm:`, `child-file-size:`, `sibling-folder:`, `descendant-file:`, `ancestor-name:`, `parent-sibling:` e `ancestor-child:`.

| Escrevendo | Acha |
|---|---|
| `quantositens:>100` | pastas pela quantidade de itens direto nelas. Também `itens:` e `childcount:` |
| `quantosarquivos:0` | só pela de arquivos. Também `childfilecount:` |
| `quantaspastas:>10` | só pela de pastas. Também `childfoldercount:` |
| `quantosabaixo:>10000` | contando todos os níveis. Também `descendantcount:`. Só os arquivos com `arquivosabaixo:` ou `descendantfilecount:`, e só as pastas com `pastasabaixo:` ou `descendantfoldercount:` |
| `quantosirmãos:0` | pela quantidade do que há ao lado, sem contar o próprio item. Também `siblingcount:`, e `arquivosirmãos:`, `siblingfilecount:`, `pastasirmãs:` e `siblingfoldercount:` |
| `vazia:` | as pastas que não têm nada. Também `empty:` |

## Repetidos

Valem dentro do resto da busca, e só para arquivos: `repetidos: ext:jpg` compara só as fotos.

| Escrevendo | Acha |
|---|---|
| `repetidos:` | os que têm outro com o mesmo nome e tamanho. Também `duplicados:` e `repeated:` |
| `dupe:` | o mesmo, só pelo nome, como no Everything. Também `find-dupes:`, `duplicated:` e `duplicates:` |
| `repetidos:tamanho;ext` | iguais em cada coisa da lista: `nome`, `parte` (o nome sem a extensão), `ext`, `tamanho`, `data`, `criação`, `acesso`, `atributos` e `pasta` (estão na mesma). Em inglês, `name`, `namepart`, `ext`, `size`, `dm`, `dc`, `da`, `attrib` e `path` |
| `sizedupe:`, `namepartdupe:`, `dmdupe:`, `dcdupe:`, `dadupe:`, `attribdupe:`, `pathdupe:` | o mesmo com uma coisa só, como no Everything |
| `únicos:tamanho` | os que não têm outro igual. Também `unique:`, que sem mais nada olha só o nome |
| `distintos:tamanho` | um de cada, tirando as cópias. Também `distinct:`, do mesmo jeito |
| `cópias:>2` | só os grupos com essa quantidade de iguais. Também `dupemin:3` e `dupemax:5` |
| `cópia-em:d:\backup` | só os que têm um dos iguais nesta pasta ou abaixo dela. Também `dupefrom:` |
| `porgrupo:1` | quantos aparecem de cada grupo. Também `dupecount:` |

As três últimas mudam os `repetidos:` ou o `dupe:` que estiver na mesma busca, como em `repetidos:tamanho cópia-em:d:\backup`. Sozinhas, valem para os de mesmo nome e tamanho.

## O que há dentro dos arquivos

Estas palavras não têm índice: cada arquivo que o resto da busca achou é aberto e lido na hora, então vale juntar com um tipo ou uma pasta. Pelo navegador elas não são respondidas.

| Escrevendo | Acha |
|---|---|
| `conteúdo:"nota fiscal"` | arquivos com este texto dentro. Também `content:` |
| `utf8content:ação`, `ansicontent:ação` | o mesmo, lendo o arquivo sempre nesta codificação. Também `asciicontent:`, `utf16content:`, `unicodecontent:` e `utf16becontent:` |
| `largura:>1920`, `altura:>1080` | imagens e vídeos pelo tamanho em pixels. Também `width:` e `height:` |
| `dimensões:1920x1080` | as duas de uma vez, e `>` ou `<` comparam a área. Também `dimensions:` |
| `profundidade-de-cor:32` | bits por pixel. Também `bitdepth:` |
| `orientação:normal` | como a câmera estava, com a palavra que o Windows usa. Também `orientation:` |
| `câmera:canon`, `fabricante:sony`, `lente:50mm` | com que a foto foi feita. Também `camera:`, `cameramodel:`, `cameramaker:` e `lens:` |
| `iso:>800`, `abertura:2,8`, `exposição:1/125`, `distância-focal:35mm` | como ela foi feita. Também `aperture:`, `fnumber:`, `exposure:` e `focallength:` |
| `tirada:2024` | quando ela foi feita, com os mesmos valores das outras datas. Também `datetaken:` e `dt:` |
| `duração:>10min` | sons e vídeos, em `1h30min`, `2:30` ou segundos. Também `duration:` e `length:` |
| `taxa-de-bits:>192kbps`, `amostragem:44100`, `canais:2`, `fps:60` | como foram gravados. Também `bitrate:`, `samplerate:`, `channels:`, `framerate:` e `quadros:` |
| `artista:caetano`, `álbum:cinema`, `título:sampa` | músicas. Também `artist:`, `album:`, `title:`, `artista-do-álbum:` e `albumartist:` |
| `compositor:jobim`, `gênero:samba`, `faixa:3`, `ano:1978` | o resto da etiqueta delas. Também `composer:`, `genre:`, `track:` e `year:` |
| `diretor:varda` | vídeos. Também `director:` |
| `autor:ana`, `assunto:contrato`, `empresa:padaria`, `categoria:fiscal` | documentos. Também `author:`, `subject:`, `company:` e `category:` |
| `páginas:>100`, `palavras:<500`, `slides:>20` | documentos pelo tamanho do texto. Também `pages:` e `words:` |
| `tag:praia`, `comentário:revisar`, `estrelas:5` | o que alguém anotou no arquivo. Também `tags:`, `keywords:`, `marcas:`, `comment:`, `rating:` |
| `descrição:instalador`, `produto:snout`, `copyright:2024` | programas. Também `description:` e `product:` |
| `versão:1.2`, `versão-do-produto:1.2` | a versão deles. Também `version:`, `fileversion:` e `productversion:` |
| `crc32:cbf43926`, `md5:9e107d9d372bb6826bd81d3542a419d6` | o arquivo com esta soma. Também `crc:`, `sha1:` e `sha256:` |
| `prop:System.Author:ana` | qualquer outra propriedade do Windows, pelo nome que aparece em "Mais colunas…". Também `propriedade:` e `property:` |
| `prop:System.Author:*` | os que têm essa propriedade, seja qual for o valor. Vale também nas outras: `artista:*` |

Duas perguntam ao próprio Snout, e não ao arquivo:

| Escrevendo | Acha |
|---|---|
| `aberturas:>3` | o que foi aberto pelo Snout mais de três vezes. Também `runcount:` |
| `aberto:hoje` | o que foi aberto por ele neste dia. Também `daterun:` e `dr:` |

Os [jeitos de comparar](#como-um-termo-é-comparado) valem nelas: `maiúsculas:conteúdo:Rio`, `palavra:artista:rio` e `regex:conteúdo:"^total: \d+"`. No conteúdo, o começo e o fim são os de cada linha. Nas somas eles não mudam nada.

Elas se juntam com o resto da busca por espaços, também dentro de um grupo: `<contrato conteúdo:multa> ext:pdf`. O `|` e o `!` valem entre elas, como em `conteúdo:multa|conteúdo:juros` e `!artista:*`, e o tipo pode vir grudado: `imagem:<largura:>4000|altura:>4000>`. O que não tem resposta é um `|` entre um nome e uma delas, um `!` num grupo com os dois, uma delas depois de `contém:` ou de outro parentesco e uma delas junto de `repetidos:`, `máximo:` e das outras que olham a lista inteira, porque quem conta essa lista é o serviço, antes de os arquivos serem lidos. A janela diz isso em vez de mostrar uma lista errada.

## Quantos aparecem

| Escrevendo | Acha |
|---|---|
| `máximo:50` | só os primeiros da lista, na ordem em que ela está. Também `limite:`, `count:` e `maxcount:` |

Com a lista ordenada por uma coluna de "Mais colunas…", que só é lida depois de a busca acabar, os 50 são os primeiros pelo nome.
