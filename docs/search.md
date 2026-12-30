# The search language

Everything the search field understands. The most common examples are in F1, and the reasons behind the choices are in [What Snout does](features.md).

The words with `:` are Everything's, and each one also has a Portuguese name. Both work with Windows in any language, with or without accents, in capitals or not, and with a hyphen in the middle if you prefer: `child-count:` is the same as `childcount:`. If a term doesn't make sense, the list is left empty and says which one it was.

## Joining terms

| Typing | Finds |
|---|---|
| `photo beach` | what matches both, in any order |
| `photo\|video` | either one. It binds tighter than the space: `beach photo\|video` asks for beach, plus one of the two |
| `!backup` | what doesn't have this. It only counts at the start of a term or of a group |
| `<photo beach>\|video` | several terms in the place of one. A group can have others inside |
| `(photo beach)\|video` | the same, when the parentheses can't be part of a name: with a `\|` inside, or with more than one word and a `!` or `\|` outside |
| `"tax return"` | the text as it is. Inside quotes no sign has a meaning |

## Names and paths

| Typing | Finds |
|---|---|
| `*.jpg` | the whole name, with `*` standing for anything and `?` for one letter |
| `photos\beach` | a piece of the path. A term with `\` or `:` also looks at the folders |
| `c:\projects\*.toml` | only what is directly in the folder, because `*` doesn't go past a backslash |
| `c:\projects\**\*.toml` | what is at any level below it |
| `d: contract`, `\\server\ contract` | only on that disk, or only in the network folders of that server |
| `ext:pdf;docx`, `extension:doc*` | files with one of these extensions. Also `extensão:` |
| `filelist:"notes.txt\|tasks.txt"` | the whole name, out of several. Also `nomes:` and `lista:` |
| `len:>100` | how many letters the name has, counting the extension. Also `namelen:`, `namelength:`, `filenamelen:`, `filenamelength:` and `comprimento:` |
| `regex:^img_\d+` | a regular expression, up to the next space. Also `expressão:` |

## How a term is compared

These words go before what you are looking for, can be combined (`file:case:Photo`) and apply to a whole group (`wholeword:<port sea>`). With `no` in front, or `sem` in Portuguese, they turn off whatever is on in the "Compare names" menu.

| Typing | Compares |
|---|---|
| `case:Photo` | with capitals as they are. Also `matchcase:` and `maiúsculas:` |
| `diacritics:café` | with accents as they are. Also `matchdiacritics:` and `acentos:` |
| `ascii:É` | each letter as it is, except for the capitals from A to Z |
| `wholeword:port` | whole words only. Also `ww:`, `wholewords:` and `palavra:` |
| `prefix:photo`, `suffix:photo` | with the start or the end of a word. Also `prefixo:` and `sufixo:` |
| `startwith:notes`, `endwith:.txt` | with the start or the end of the name. Also `startswith:`, `começa:`, `comecacom:`, `endswith:`, `termina:` and `terminacom:` |
| `exact:notes.txt` | with the whole name. Also `wfn:`, `wholefilename:`, `exato:` and `nomeinteiro:` |
| `path:photos` | with the whole path. Also `matchpath:` and `caminho:`; `nopath:` looks only at the name |

## Type

On their own they leave only the items of that type, and attached to a term they apply to it: `picture:beach`, `folder:size:>1gb`.

| Typing | Finds |
|---|---|
| `file:`, `folder:` | only one of the two. Also `files:`, `arquivo:`, `arquivos:`, `folders:`, `pasta:` and `pastas:` |
| `picture:`, `pic:` | pictures. Also `imagem:` and `foto:` |
| `video:`, `audio:` | videos and sounds. They are the same words in Portuguese |
| `document:` | documents. Also `doc:` and `documento:` |
| `compressed:` | archives. Also `zip:` and `compactado:` |
| `program:` | programs. Also `exe:` and `programa:` |
| `code:` | source code. Also `código:` |
| `type:"jpg picture"` | what the Type column shows, in either language. Also `tipo:` |

## Size and attributes

A size can come with `>`, `>=`, `<`, `<=`, `=` or `!=`, be a range (`1mb..5mb`, with one of the sides empty if need be) or a list in which matching one is enough (`size:0;>1gb`).

| Typing | Finds |
|---|---|
| `size:>1gb` | by size, in `b`, `kb`, `mb`, `gb` or `tb`. A folder has the size of what is inside it. Also `tamanho:` |
| `size:large` | Explorer's ranges: `empty`, `tiny` up to 10 KB, `small` up to 100 KB, `medium` up to 1 MB, `large` up to 16 MB, `huge` up to 128 MB and `gigantic`. In Portuguese, `vazio`, `minúsculo`, `pequeno`, `médio`, `grande`, `enorme` and `gigantesco` |
| `attributes:h` | by the letters Explorer shows: `r` read-only, `h` hidden, `s` system, `a` ready for archiving, `c` compressed, `e` encrypted, `l` link, `t` temporary, `o` offline, `i` left out of the Windows search, `p` sparse or always on this device, `u` only in the cloud when not in use, `m` to be downloaded from the cloud, `v` and `x` from ReFS, `d` folder and `n` none. Also `attribute:`, `attrib:`, `attribs:`, `attr:`, `atributos:` and `atributo:` |
| `attributes:rh`, `attributes:r!h`, `attributes:r;h` | both, one without the other, or either one |
| `attributes:hidden`, `attributes:0x22` | the same spelled out, in English or in Portuguese, or with the Windows number |

## Dates

They take `>`, `<`, ranges and lists, like the size. The creation and last access dates are the ones on disk. The last change is when Snout saw the item being created, renamed, moved or modified, and what hasn't changed since the index was made has none.

| Typing | Finds |
|---|---|
| `date:today` | by the date modified. Also `dm:`, `datemodified:`, `data:`, `modificado:` and `modificação:` |
| `created:yesterday` | by the date created. Also `dc:`, `datecreated:`, `criação:` and `criado:` |
| `accessed:>2024` | by the last access. Also `da:`, `dateaccessed:`, `acesso:` and `acessado:` |
| `changed:1hour` | by the last change seen. Also `rc:`, `recentchange:`, `recentlychanged:`, `daterecentlychanged:`, `mudou:` and `mudança:` |

What can come after them:

| Typing | Means |
|---|---|
| `date:2024`, `date:2024-06`, `date:2024-06-15` | a year, a month or a day. Also `06/2024`, `20240615`, `june/2024` and `jun2024`. In `06/15/2024` and `06/15`, the day and the month go in the order of your region |
| `date:2026-12-28T14:30`, `date:yesterdayT9` | an hour, a minute or a second of a day. Without the day, as in `date:9:00..10:30`, it is today's |
| `date:today`, `date:yesterday`, `date:monday`, `date:december` | the day, or the most recent day of the week or month with that name |
| `date:week`, `date:thismonth`, `date:thisyear` | the current week, month or year |
| `date:prevweek`, `date:prevyear`, `date:prev2months` | the ones that came before this one |
| `date:mtd`, `date:ytd` | from the start of the month, or of the year, until today |
| `date:7days`, `date:2weeks`, `date:3months` | whole days, counting today |
| `date:2hours`, `date:30min`, `date:45sec` | counting back from now, and the list is redone as time goes by |
| `date:last7days`, `date:last2hours`, `date:lastweek` | also back from now, to the second, as in Everything. With `next`, forward |
| `changed:unknown`, `changed:!unknown` | the ones that have no date and the ones that do |

All of this can also be written in Portuguese, as in `data:hoje`, `data:segunda`, `data:junho/2024`, `data:semanapassada`, `data:7dias`, `data:últimas2horas` and `mudou:desconhecida`.

## Place

| Typing | Finds |
|---|---|
| `parent:c:\photos` | what is directly in the folder, without what is in its subfolders. Also `parentfullpath:`, `infolder:`, `nosubfolders:`, `pai:`, `dentro:`, `napasta:` and `semsubpastas:` |
| `ancestor:c:\photos`, `ancestor:photos` | everything below the folder, at any level. Without the path, it applies to every folder with exactly that name. Also `ancestral:` and `abaixo:` |
| `full-path-len:>259` | how many letters the whole path has, with the name. The ones over 259 are the ones many programs can't open. Also `full-path-length:`, `path-and-name-len:`, `path-and-name-length:`, `path-name-len:`, `path-name-length:` and `comprimento-do-caminho:` |
| `depth:1` | how many folders there are above the item: 0 is the disk itself. Also `parents:`, `parentcount:`, `profundidade:` and `nível:` |
| `root:` | the disks. Also `raiz:` |

## What is around an item

These words look at the relatives of an item: the children and descendants of a folder, the parent and ancestors of anything, and the siblings, which are what is in the same folder. The term or group that comes next says what the relative has to be. Four of them fit in a search.

| Typing | Finds |
|---|---|
| `child:*.rs` | the folders that have, directly in them, something that matches the term or group that follows, as in `child:<photo !*.tmp>`. Also `childname:`, `contém:` and `filho:` |
| `descendant:*.rs` | the ones that have it at any level. Also `descendente:` |
| `sibling:package.json` | what has it alongside, in the same folder. The item itself doesn't count. Also `irmão:` |
| `parent:<size:>1gb>` | what is directly in a folder that matches the group. Also `infolder:<…>`, `pai:<…>` and `dentro:<…>`. Without the group, they expect the whole name or the path |
| `ancestor:<date:today>` | what is at any level below one of these. Also `ancestral:<…>` and `abaixo:<…>` |

Attached to one of them, another word says what to look at in the relative, with or without a hyphen: `parent-size:>1gb`, `child-date:today`, `sibling-file:photo`, `parent-name:photo`. That is how Everything's own words work here, such as `child-dm:`, `child-file-size:`, `sibling-folder:`, `descendant-file:`, `ancestor-name:`, `parent-sibling:` and `ancestor-child:`, and the Portuguese ones too, such as `pai-tamanho:` and `irmão-arquivo:`.

| Typing | Finds |
|---|---|
| `childcount:>100` | folders by the number of items directly in them. Also `quantositens:` and `itens:` |
| `childfilecount:0` | only by the number of files. Also `quantosarquivos:` |
| `childfoldercount:>10` | only by the number of folders. Also `quantaspastas:` |
| `descendantcount:>10000` | counting every level. Also `quantosabaixo:`. Only the files with `descendantfilecount:` or `arquivosabaixo:`, and only the folders with `descendantfoldercount:` or `pastasabaixo:` |
| `siblingcount:0` | by how much there is alongside, not counting the item itself. Also `quantosirmãos:`, and `siblingfilecount:`, `arquivosirmãos:`, `siblingfoldercount:` and `pastasirmãs:` |
| `empty:` | the folders that have nothing. Also `vazia:` |

## Duplicates

They apply within the rest of the search, and only to files: `repeated: ext:jpg` compares only the photos.

| Typing | Finds |
|---|---|
| `repeated:` | the ones that have another with the same name and size. Also `repetidos:` and `duplicados:` |
| `dupe:` | the same, by name only, as in Everything. Also `find-dupes:`, `duplicated:` and `duplicates:` |
| `repeated:size;ext` | equal in each thing on the list: `name`, `namepart` (the name without the extension), `ext`, `size`, `dm`, `dc`, `da`, `attrib` and `path` (they are in the same folder). In Portuguese, `nome`, `parte`, `ext`, `tamanho`, `data`, `criação`, `acesso`, `atributos` and `pasta` |
| `sizedupe:`, `namepartdupe:`, `dmdupe:`, `dcdupe:`, `dadupe:`, `attribdupe:`, `pathdupe:` | the same with a single thing, as in Everything |
| `unique:size` | the ones that have no equal. With nothing after it, it only looks at the name. Also `únicos:`, which then looks at the name and the size |
| `distinct:size` | one of each, leaving out the copies. Also `distintos:`, with the same difference |
| `dupemin:3`, `dupemax:5` | only the groups with at least, or at most, this many equal files. Also `cópias:>2`, which takes signs and ranges |
| `dupefrom:d:\backup` | only the ones that have one of their equals in this folder or below it. Also `cópia-em:` |
| `dupecount:1` | how many are shown from each group. Also `porgrupo:` |

The last three rows change the `repeated:` or the `dupe:` in the same search, as in `repeated:size dupefrom:d:\backup`. On their own, they apply to files with the same name and size.

## What is inside the files

These words have no index: each file found by the rest of the search is opened and read on the spot, so it pays to combine them with a type or a folder. From a browser they aren't answered.

| Typing | Finds |
|---|---|
| `content:"tax return"` | files with this text inside. Also `conteúdo:` |
| `utf8content:café`, `ansicontent:café` | the same, always reading the file in this encoding. Also `asciicontent:`, `utf16content:`, `unicodecontent:` and `utf16becontent:` |
| `width:>1920`, `height:>1080` | pictures and videos by their size in pixels. Also `largura:` and `altura:` |
| `dimensions:1920x1080` | both at once, and `>` or `<` compare the area. Also `dimensões:` |
| `bitdepth:32` | bits per pixel. Also `profundidade-de-cor:` |
| `orientation:normal` | how the camera was held, with the word Windows uses. Also `orientação:` |
| `camera:canon`, `cameramaker:sony`, `lens:50mm` | what the photo was taken with. Also `cameramodel:`, `câmera:`, `fabricante:` and `lente:` |
| `iso:>800`, `aperture:2.8`, `exposure:1/125`, `focallength:35mm` | how it was taken. Also `fnumber:`, `abertura:`, `exposição:` and `distância-focal:` |
| `datetaken:2024` | when it was taken, with the same values as the other dates. Also `dt:` and `tirada:` |
| `duration:>10min` | sounds and videos, in `1h30min`, `2:30` or seconds. Also `length:` and `duração:` |
| `bitrate:>192kbps`, `samplerate:44100`, `channels:2`, `fps:60` | how they were recorded. Also `framerate:`, `taxa-de-bits:`, `amostragem:`, `canais:` and `quadros:` |
| `artist:coltrane`, `album:"blue train"`, `title:"moment's notice"` | music. Also `albumartist:`, `artista:`, `álbum:`, `título:` and `artista-do-álbum:` |
| `composer:jobim`, `genre:samba`, `track:3`, `year:1978` | the rest of the music tags. Also `compositor:`, `gênero:`, `faixa:` and `ano:` |
| `director:varda` | videos. Also `diretor:` |
| `author:ana`, `subject:contract`, `company:bakery`, `category:tax` | documents. Also `autor:`, `assunto:`, `empresa:` and `categoria:` |
| `pages:>100`, `words:<500`, `slides:>20` | documents by the length of the text. Also `páginas:` and `palavras:` |
| `tag:beach`, `comment:review`, `rating:5` | what someone noted in the file. Also `tags:`, `keywords:`, `marcas:`, `comentário:` and `estrelas:` |
| `description:installer`, `product:snout`, `copyright:2024` | programs. Also `descrição:` and `produto:` |
| `version:1.2`, `productversion:1.2` | their version. Also `fileversion:`, `versão:` and `versão-do-produto:` |
| `crc32:cbf43926`, `md5:9e107d9d372bb6826bd81d3542a419d6` | the file with this checksum. Also `crc:`, `sha1:` and `sha256:` |
| `prop:System.Author:ana` | any other Windows property, by the name shown in "More columns…". Also `property:` and `propriedade:` |
| `prop:System.Author:*` | the ones that have this property, whatever its value. It works with the others too: `artist:*` |

Two of them ask Snout itself, and not the file:

| Typing | Finds |
|---|---|
| `runcount:>3` | what was opened from Snout more than three times. Also `aberturas:` |
| `daterun:today` | what was opened from it on this day. Also `dr:` and `aberto:` |

The [ways of comparing](#how-a-term-is-compared) work with them: `case:content:May`, `wholeword:artist:cat` and `regex:content:"^total: \d+"`. In the content, the start and the end are those of each line. In the checksums they change nothing.

They join the rest of the search with spaces, inside a group as well: `<contract content:invoice> ext:pdf`. The `|` and the `!` work among them, as in `content:invoice|content:interest` and `!artist:*`, and the type can be attached: `picture:<width:>4000|height:>4000>`. What has no answer is a `|` between a name and one of them, a `!` on a group that has both, one of them after `child:` or another relative, and one of them together with `repeated:`, `count:` and the others that look at the whole list, because the service is what counts that list, before the files are read. The window says so instead of showing a wrong list.

## How many are shown

| Typing | Finds |
|---|---|
| `count:50` | only the first ones in the list, in the order it is in. Also `maxcount:`, `máximo:` and `limite:` |

With the list sorted by a column from "More columns…", which is only read after the search ends, the 50 are the first ones by name.
