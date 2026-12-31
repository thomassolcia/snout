# Search guide

Type any part of a name. The order of the words, capitals and accents don't matter, and everything here can be combined. F1 shows examples inside the app.

On Linux, write paths with `/` instead of `\`.

## Names and folders

| Search | Finds |
|---|---|
| `photo beach` | both words |
| `photo\|video` | either one |
| `!backup` | without this word |
| `"tax return"` | the exact text |
| `<photo beach>\|video` | a group in place of a word |
| `*.jpg` | the whole name. `*` is anything and `?` is one letter |
| `ext:pdf;docx` | by extension |
| `photos\beach` | part of the path |
| `c:\projects\*.toml` | directly in the folder |
| `c:\projects\**\*.toml` | at any level below it |
| `regex:^img_\d+` | a regular expression |

## Type, size and date

| Search | Finds |
|---|---|
| `picture:`, `video:`, `audio:`, `document:` | only this type |
| `compressed:`, `program:`, `code:` | the other types |
| `file:`, `folder:` | only files, or only folders |
| `size:>1gb`, `size:1mb..5mb` | by size |
| `date:today`, `date:2024`, `date:2024-06-15` | by the date modified |
| `date:7days`, `date:prevweek`, `date:2hours` | by how long ago |
| `created:yesterday`, `accessed:>2024` | by the other dates |
| `changed:1hour` | created, renamed, moved or modified |
| `attributes:hidden` | by attribute, also by letter, as in `attributes:h` |

A type can stick to a word, as in `picture:beach`.

## Inside files

These open each file, so narrow the search first: `ext:pdf content:invoice`.

| Search | Finds |
|---|---|
| `content:"tax return"` | by the text inside |
| `width:>1920`, `dimensions:1920x1080` | pictures and videos by size |
| `duration:>10min`, `artist:coltrane` | sounds and videos |
| `camera:canon`, `datetaken:2024` | photos |
| `author:ana`, `pages:>100` | documents |
| `md5:9e107d9d372bb6826bd81d3542a419d6` | by checksum. Also `crc32:`, `sha1:` and `sha256:` |
| `prop:System.Author:ana` | any other Windows property |

## Folders and their contents

| Search | Finds |
|---|---|
| `parent:c:\photos` | what is directly in the folder |
| `ancestor:c:\photos` | what is at any level below it |
| `child:*.rs` | folders that have this directly in them |
| `descendant:*.rs` | folders that have this at any level |
| `sibling:package.json` | what has this next to it |
| `childcount:>100` | folders by how many items they have |
| `empty:` | empty folders |

A second word says what to look at: `parent-size:>1gb`, `child-date:today`.

## Duplicates

| Search | Finds |
|---|---|
| `repeated:` | files with the same name and size as another |
| `repeated:size;ext` | the same, comparing what you choose |
| `unique:size` | files with no equal |
| `distinct:size` | one of each |
| `dupefrom:d:\backup` | files with a copy in this folder |

You can compare `name`, `namepart`, `ext`, `size`, `dm`, `dc`, `da`, `attrib` and `path`.

## Exact matches

| Search | Matches |
|---|---|
| `case:Photo` | capitals |
| `diacritics:café` | accents |
| `wholeword:port` | whole words |
| `startwith:notes`, `endwith:.txt` | the start or the end of the name |
| `exact:notes.txt` | the whole name |
| `path:photos` | the whole path |

With `no` in front, as in `nocase:`, they turn the option off.

## Every word

Each word has a name in English and in Portuguese. Both always work, with or without accents and hyphens.

<details>
<summary>Show the full list</summary>

| Meaning | Words |
|---|---|
| extension | `ext:`, `extension:`, `extensão:` |
| any name of a list | `filelist:`, `nomes:`, `lista:` |
| letters in the name | `len:`, `namelen:`, `namelength:`, `filenamelen:`, `filenamelength:`, `comprimento:` |
| letters in the whole path | `full-path-len:`, `full-path-length:`, `path-and-name-len:`, `path-and-name-length:`, `path-name-len:`, `path-name-length:`, `comprimento-do-caminho:` |
| regular expression | `regex:`, `expressão:` |
| files | `file:`, `files:`, `arquivo:`, `arquivos:` |
| folders | `folder:`, `folders:`, `pasta:`, `pastas:` |
| pictures | `picture:`, `pic:`, `imagem:`, `foto:` |
| videos | `video:` |
| sounds | `audio:` |
| documents | `document:`, `doc:`, `documento:` |
| archives | `compressed:`, `zip:`, `compactado:` |
| programs | `program:`, `exe:`, `programa:` |
| source code | `code:`, `código:` |
| text of the Type column | `type:`, `tipo:` |
| size | `size:`, `tamanho:` |
| attributes | `attributes:`, `attribute:`, `attrib:`, `attribs:`, `attr:`, `atributos:`, `atributo:` |
| date modified | `date:`, `dm:`, `datemodified:`, `data:`, `modificado:`, `modificação:` |
| date created | `created:`, `dc:`, `datecreated:`, `criação:`, `criado:` |
| last access | `accessed:`, `da:`, `dateaccessed:`, `acesso:`, `acessado:` |
| last change | `changed:`, `rc:`, `recentchange:`, `recentlychanged:`, `daterecentlychanged:`, `mudou:`, `mudança:` |
| only the first ones | `count:`, `maxcount:`, `máximo:`, `limite:` |
| directly in this folder | `parent:`, `parentfullpath:`, `infolder:`, `nosubfolders:`, `pai:`, `dentro:`, `napasta:`, `semsubpastas:` |
| below this folder | `ancestor:`, `ancestral:`, `abaixo:` |
| folders above it | `depth:`, `parents:`, `parentcount:`, `profundidade:`, `nível:` |
| disks | `root:`, `raiz:` |
| has this in it | `child:`, `contém:`, `filho:` |
| has this at any level | `descendant:`, `descendente:` |
| has this next to it | `sibling:`, `irmão:` |
| items in it | `childcount:`, `quantositens:`, `itens:` |
| files in it | `childfilecount:`, `quantosarquivos:` |
| folders in it | `childfoldercount:`, `quantaspastas:` |
| items at any level | `descendantcount:`, `quantosabaixo:` |
| files at any level | `descendantfilecount:`, `arquivosabaixo:` |
| folders at any level | `descendantfoldercount:`, `pastasabaixo:` |
| items next to it | `siblingcount:`, `quantosirmãos:` |
| files next to it | `siblingfilecount:`, `arquivosirmãos:` |
| folders next to it | `siblingfoldercount:`, `pastasirmãs:` |
| empty folders | `empty:`, `vazia:` |
| duplicates, by name and size | `repeated:`, `repetidos:`, `duplicados:` |
| duplicates, by name only | `dupe:`, `find-dupes:`, `duplicated:`, `duplicates:` |
| no equal | `unique:`, `únicos:` |
| one of each | `distinct:`, `distintos:` |
| how many copies | `cópias:` |
| at least this many copies | `dupemin:` |
| at most this many copies | `dupemax:` |
| a copy in this folder | `dupefrom:`, `cópia-em:` |
| how many of each group | `dupecount:`, `porgrupo:` |
| match capitals | `case:`, `matchcase:`, `maiúsculas:` |
| match accents | `diacritics:`, `matchdiacritics:`, `acentos:` |
| match all but A to Z capitals | `ascii:` |
| whole words | `wholeword:`, `ww:`, `wholewords:`, `palavra:` |
| start of a word | `prefix:`, `prefixo:` |
| end of a word | `suffix:`, `sufixo:` |
| start of the name | `startwith:`, `startswith:`, `começa:`, `comecacom:` |
| end of the name | `endwith:`, `endswith:`, `termina:`, `terminacom:` |
| whole name | `exact:`, `wfn:`, `wholefilename:`, `exato:`, `nomeinteiro:` |
| whole path | `path:`, `matchpath:`, `caminho:` |
| text inside | `content:`, `conteúdo:` |
| text in UTF-8 | `utf8content:` |
| text in UTF-16 | `utf16content:`, `unicodecontent:` |
| text in UTF-16 BE | `utf16becontent:` |
| text in the Windows encoding | `ansicontent:`, `asciicontent:` |
| width | `width:`, `largura:` |
| height | `height:`, `altura:` |
| width and height | `dimensions:`, `dimensões:` |
| bits per pixel | `bitdepth:`, `profundidade-de-cor:` |
| orientation | `orientation:`, `orientação:` |
| date taken | `datetaken:`, `dt:`, `tirada:` |
| camera | `câmera:`, `cameramodel:` |
| camera maker | `cameramaker:`, `fabricante:` |
| lens | `lens:`, `lente:` |
| ISO | `iso:` |
| aperture | `aperture:`, `fnumber:`, `abertura:` |
| exposure | `exposure:`, `exposição:` |
| focal length | `focallength:`, `distância-focal:` |
| duration | `duration:`, `length:`, `duração:` |
| bit rate | `bitrate:`, `taxa-de-bits:` |
| sample rate | `samplerate:`, `amostragem:` |
| channels | `channels:`, `canais:` |
| frames per second | `fps:`, `framerate:`, `quadros:` |
| title | `title:`, `título:` |
| artist | `artist:`, `artista:` |
| album artist | `albumartist:`, `artista-do-álbum:` |
| album | `álbum:` |
| composer | `composer:`, `compositor:` |
| genre | `genre:`, `gênero:` |
| track | `track:`, `faixa:` |
| year | `year:`, `ano:` |
| director | `director:`, `diretor:` |
| author | `author:`, `autor:` |
| subject | `subject:`, `assunto:` |
| category | `category:`, `categoria:` |
| company | `company:`, `empresa:` |
| pages | `pages:`, `páginas:` |
| words | `words:`, `palavras:` |
| slides | `slides:` |
| tags | `tag:`, `tags:`, `keywords:`, `marcas:` |
| comment | `comment:`, `comentário:` |
| stars | `rating:`, `estrelas:` |
| program description | `description:`, `descrição:` |
| product | `product:`, `produto:` |
| file version | `version:`, `fileversion:`, `versão:` |
| product version | `productversion:`, `versão-do-produto:` |
| copyright | `copyright:` |
| CRC-32 checksum | `crc32:`, `crc:` |
| MD5 checksum | `md5:` |
| SHA-1 checksum | `sha1:` |
| SHA-256 checksum | `sha256:` |
| any Windows property | `prop:`, `property:`, `propriedade:` |
| times opened from Snout | `runcount:`, `aberturas:` |
| last opened from Snout | `daterun:`, `dr:`, `aberto:` |


</details>
