# Guia de busca

Digite qualquer parte de um nome. A ordem das palavras, as maiúsculas e os acentos não importam, e tudo aqui pode ser misturado. O F1 mostra exemplos dentro do app.

No Linux, escreva os caminhos com `/` no lugar de `\`.

## Nomes e pastas

| Digite | Para achar |
|---|---|
| `foto praia` | as duas palavras |
| `foto\|vídeo` | uma ou outra |
| `!backup` | sem essa palavra |
| `"nota fiscal"` | o texto exato |
| `<foto praia>\|vídeo` | um grupo no lugar de uma palavra |
| `*.jpg` | o nome inteiro. `*` é qualquer coisa e `?` é uma letra |
| `ext:pdf;docx` | pela extensão |
| `fotos\praia` | parte do caminho |
| `c:\projetos\*.toml` | direto na pasta |
| `c:\projetos\**\*.toml` | em qualquer nível abaixo dela |
| `regex:^img_\d+` | uma expressão regular |

## Tipo, tamanho e data

| Digite | Para achar |
|---|---|
| `imagem:`, `vídeo:`, `áudio:`, `documento:` | só esse tipo |
| `compactado:`, `programa:`, `código:` | os outros tipos |
| `arquivo:`, `pasta:` | só arquivos, ou só pastas |
| `tamanho:>1gb`, `tamanho:1mb..5mb` | pelo tamanho |
| `data:hoje`, `data:2024`, `data:15/06/2024` | pela data de modificação |
| `data:7dias`, `data:semanapassada`, `data:2horas` | por há quanto tempo |
| `criação:ontem`, `acesso:>2024` | pelas outras datas |
| `mudou:1hora` | criado, renomeado, movido ou alterado |
| `atributos:oculto` | pelo atributo, também pela letra, como em `atributos:h` |

O tipo pode grudar numa palavra, como em `imagem:praia`.

## Dentro dos arquivos

Estas abrem cada arquivo, então estreite a busca antes: `ext:pdf conteúdo:contrato`.

| Digite | Para achar |
|---|---|
| `conteúdo:"nota fiscal"` | pelo texto de dentro |
| `largura:>1920`, `dimensões:1920x1080` | imagens e vídeos pelo tamanho |
| `duração:>10min`, `artista:jobim` | sons e vídeos |
| `câmera:canon`, `tirada:2024` | fotos |
| `autor:ana`, `páginas:>100` | documentos |
| `md5:9e107d9d372bb6826bd81d3542a419d6` | pela soma de verificação. Também `crc32:`, `sha1:` e `sha256:` |
| `prop:System.Author:ana` | qualquer outra propriedade do Windows |

## Pastas e o que há nelas

| Digite | Para achar |
|---|---|
| `dentro:c:\fotos` | o que está direto na pasta |
| `abaixo:c:\fotos` | o que está em qualquer nível abaixo dela |
| `contém:*.rs` | pastas que têm isso direto nelas |
| `descendente:*.rs` | pastas que têm isso em qualquer nível |
| `irmão:package.json` | o que tem isso ao lado |
| `quantositens:>100` | pastas pela quantidade de itens |
| `vazia:` | pastas vazias |

Uma segunda palavra diz o que olhar: `pai-tamanho:>1gb`, `filho-data:hoje`.

## Repetidos

| Digite | Para achar |
|---|---|
| `repetidos:` | arquivos com o mesmo nome e tamanho de outro |
| `repetidos:tamanho;ext` | o mesmo, comparando o que você escolher |
| `únicos:tamanho` | arquivos sem outro igual |
| `distintos:tamanho` | um de cada |
| `cópia-em:d:\backup` | arquivos com uma cópia nessa pasta |

Dá para comparar `nome`, `parte`, `ext`, `tamanho`, `data`, `criação`, `acesso`, `atributos` e `pasta`.

## Comparação exata

| Digite | Para diferenciar |
|---|---|
| `maiúsculas:Foto` | maiúsculas |
| `acentos:avó` | acentos |
| `palavra:rio` | palavras inteiras |
| `começa:nota`, `termina:.txt` | o começo ou o fim do nome |
| `exato:notas.txt` | o nome inteiro |
| `caminho:fotos` | o caminho inteiro |

Com `sem` na frente, como em `semacentos:`, elas desligam a opção.

## Todas as palavras

Cada palavra tem um nome em português e outro em inglês. Os dois sempre valem, com ou sem acento e hífen.

<details>
<summary>Mostrar a lista completa</summary>

| Significado | Palavras |
|---|---|
| extensão | `ext:`, `extensão:`, `extension:` |
| qualquer nome de uma lista | `nomes:`, `lista:`, `filelist:` |
| letras no nome | `comprimento:`, `len:`, `namelen:`, `namelength:`, `filenamelen:`, `filenamelength:` |
| letras no caminho inteiro | `comprimento-do-caminho:`, `full-path-len:`, `full-path-length:`, `path-and-name-len:`, `path-and-name-length:`, `path-name-len:`, `path-name-length:` |
| expressão regular | `regex:`, `expressão:` |
| arquivos | `arquivo:`, `arquivos:`, `file:`, `files:` |
| pastas | `pasta:`, `pastas:`, `folder:`, `folders:` |
| imagens | `imagem:`, `foto:`, `pic:`, `picture:` |
| vídeos | `vídeo:` |
| sons | `áudio:` |
| documentos | `documento:`, `doc:`, `document:` |
| compactados | `compactado:`, `zip:`, `compressed:` |
| programas | `programa:`, `exe:`, `program:` |
| código | `código:`, `code:` |
| texto da coluna Tipo | `tipo:`, `type:` |
| tamanho | `tamanho:`, `size:` |
| atributos | `atributos:`, `atributo:`, `attrib:`, `attribs:`, `attr:`, `attribute:`, `attributes:` |
| data de modificação | `data:`, `date:`, `dm:`, `datemodified:`, `modificado:`, `modificação:` |
| data de criação | `criação:`, `criado:`, `created:`, `dc:`, `datecreated:` |
| último acesso | `acesso:`, `acessado:`, `accessed:`, `da:`, `dateaccessed:` |
| última mudança | `mudou:`, `mudança:`, `changed:`, `rc:`, `recentchange:`, `recentlychanged:`, `daterecentlychanged:` |
| só os primeiros | `máximo:`, `limite:`, `count:`, `maxcount:` |
| direto nesta pasta | `dentro:`, `napasta:`, `semsubpastas:`, `pai:`, `parent:`, `parentfullpath:`, `infolder:`, `nosubfolders:` |
| abaixo desta pasta | `abaixo:`, `ancestral:`, `ancestor:` |
| pastas acima | `profundidade:`, `nível:`, `depth:`, `parents:`, `parentcount:` |
| discos | `raiz:`, `root:` |
| tem isso dentro | `contém:`, `filho:`, `child:` |
| tem isso em qualquer nível | `descendente:`, `descendant:` |
| tem isso ao lado | `irmão:`, `sibling:` |
| itens dentro | `child-count:`, `quantositens:`, `itens:` |
| arquivos dentro | `quantosarquivos:`, `childfilecount:` |
| pastas dentro | `quantaspastas:`, `childfoldercount:` |
| itens em qualquer nível | `quantosabaixo:`, `descendantcount:` |
| arquivos em qualquer nível | `arquivosabaixo:`, `descendantfilecount:` |
| pastas em qualquer nível | `pastasabaixo:`, `descendantfoldercount:` |
| itens ao lado | `quantosirmãos:`, `siblingcount:` |
| arquivos ao lado | `arquivosirmãos:`, `siblingfilecount:` |
| pastas ao lado | `pastasirmãs:`, `siblingfoldercount:` |
| pastas vazias | `vazia:`, `empty:` |
| repetidos, por nome e tamanho | `repetidos:`, `duplicados:`, `repeated:` |
| repetidos, só por nome | `dupe:`, `find-dupes:`, `duplicated:`, `duplicates:` |
| sem outro igual | `únicos:`, `unique:` |
| um de cada | `distintos:`, `distinct:` |
| quantas cópias | `cópias:` |
| pelo menos tantas cópias | `dupemin:` |
| no máximo tantas cópias | `dupemax:` |
| uma cópia nesta pasta | `cópia-em:`, `dupefrom:` |
| quantos de cada grupo | `porgrupo:`, `dupecount:` |
| diferencia maiúsculas | `maiúsculas:`, `case:`, `matchcase:` |
| diferencia acentos | `acentos:`, `diacritics:`, `matchdiacritics:` |
| diferencia tudo, menos maiúsculas de A a Z | `ascii:` |
| palavras inteiras | `palavra:`, `ww:`, `wholeword:`, `wholewords:` |
| começo de uma palavra | `prefixo:`, `prefix:` |
| fim de uma palavra | `sufixo:`, `suffix:` |
| começo do nome | `começa:`, `comecacom:`, `startwith:`, `startswith:` |
| fim do nome | `termina:`, `terminacom:`, `endwith:`, `endswith:` |
| nome inteiro | `exato:`, `nomeinteiro:`, `wfn:`, `wholefilename:`, `exact:` |
| caminho inteiro | `caminho:`, `path:`, `matchpath:` |
| texto de dentro | `conteúdo:`, `content:` |
| texto em UTF-8 | `utf8content:` |
| texto em UTF-16 | `utf16content:`, `unicodecontent:` |
| texto em UTF-16 BE | `utf16becontent:` |
| texto na codificação do Windows | `ansicontent:`, `asciicontent:` |
| largura | `largura:`, `width:` |
| altura | `altura:`, `height:` |
| largura e altura | `dimensões:`, `dimensions:` |
| bits por pixel | `profundidade-de-cor:`, `bitdepth:` |
| orientação | `orientação:`, `orientation:` |
| data da foto | `tirada:`, `datetaken:`, `dt:` |
| câmera | `câmera:`, `cameramodel:` |
| fabricante da câmera | `fabricante:`, `cameramaker:` |
| lente | `lente:`, `lens:` |
| ISO | `iso:` |
| abertura | `abertura:`, `aperture:`, `fnumber:` |
| exposição | `exposição:`, `exposure:` |
| distância focal | `distância-focal:`, `focallength:` |
| duração | `duração:`, `duration:`, `length:` |
| taxa de bits | `taxa-de-bits:`, `bitrate:` |
| amostragem | `amostragem:`, `samplerate:` |
| canais | `canais:`, `channels:` |
| quadros por segundo | `fps:`, `framerate:`, `quadros:` |
| título | `título:`, `title:` |
| artista | `artista:`, `artist:` |
| artista do álbum | `artista-do-álbum:`, `albumartist:` |
| álbum | `álbum:` |
| compositor | `compositor:`, `composer:` |
| gênero | `gênero:`, `genre:` |
| faixa | `faixa:`, `track:` |
| ano | `ano:`, `year:` |
| diretor | `diretor:`, `director:` |
| autor | `autor:`, `author:` |
| assunto | `assunto:`, `subject:` |
| categoria | `categoria:`, `category:` |
| empresa | `empresa:`, `company:` |
| páginas | `páginas:`, `pages:` |
| palavras | `palavras:`, `words:` |
| slides | `slides:` |
| marcas | `tag:`, `tags:`, `keywords:`, `marcas:` |
| comentário | `comentário:`, `comment:` |
| estrelas | `estrelas:`, `rating:` |
| descrição do programa | `descrição:`, `description:` |
| produto | `produto:`, `product:` |
| versão do arquivo | `versão:`, `version:`, `fileversion:` |
| versão do produto | `versão-do-produto:`, `productversion:` |
| copyright | `copyright:` |
| soma CRC-32 | `crc32:`, `crc:` |
| soma MD5 | `md5:` |
| soma SHA-1 | `sha1:` |
| soma SHA-256 | `sha256:` |
| qualquer propriedade do Windows | `prop:`, `propriedade:`, `property:` |
| vezes aberto pelo Snout | `aberturas:`, `runcount:` |
| última vez aberto pelo Snout | `aberto:`, `daterun:`, `dr:` |


</details>
