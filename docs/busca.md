# A linguagem de busca

Tudo o que o campo de busca entende. Os exemplos mais comuns estão no F1, e o porquê das escolhas, no [README](../README.md).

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
| `ext:pdf;docx`, `extensão:doc*` | arquivos com uma dessas extensões. Também `extension:` |
| `nomes:"notas.txt\|tarefas.txt"` | o nome inteiro, entre vários. Também `lista:` e `filelist:` |
| `comprimento:>100` | quantas letras o nome tem, contando a extensão. Também `len:`, `length:`, `namelen:`, `namelength:`, `filenamelen:` e `filenamelength:` |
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

## Tamanho, data e contagens

Um valor pode vir com `>`, `>=`, `<`, `<=`, `=` ou `!=`, ser uma faixa (`1mb..5mb`, com um dos lados vazio se for o caso) ou uma lista em que basta um servir (`tamanho:0;>1gb`).

| Escrevendo | Acha |
|---|---|
| `tamanho:>1gb` | pelo tamanho, em `b`, `kb`, `mb`, `gb` ou `tb`. Uma pasta tem o do que há dentro dela. Também `size:` |
| `tamanho:grande` | as faixas do Explorer: `vazio`, `minúsculo` até 10 KB, `pequeno` até 100 KB, `médio` até 1 MB, `grande` até 16 MB, `enorme` até 128 MB e `gigantesco`. Em inglês, `empty`, `tiny`, `small`, `medium`, `large`, `huge` e `gigantic` |
| `data:hoje`, `data:06/2024` | pela data de modificação. Também `date:`, `dm:`, `datemodified:`, `modificado:` e `modificação:` |

## Lugar

| Escrevendo | Acha |
|---|---|
| `dentro:c:\fotos` | o que está direto na pasta, sem o que há nas de dentro. Também `napasta:`, `semsubpastas:`, `parent:`, `infolder:` e `nosubfolders:` |
| `profundidade:1` | quantas pastas há acima do item: 0 é o próprio disco. Também `nivel:`, `depth:`, `parents:` e `parentcount:` |
| `raiz:` | os discos. Também `root:` |

## O que há dentro das pastas

Só pastas aparecem, e conta só o que está direto nelas.

| Escrevendo | Acha |
|---|---|
| `contém:*.rs` | as que têm algo que atenda ao termo ou ao grupo seguinte, como em `contém:<foto !*.tmp>`. Também `filho:`, `child:` e `childname:`. Cabem quatro numa busca |
| `quantositens:>100` | pela quantidade de itens. Também `itens:` e `childcount:` |
| `quantosarquivos:0` | só pela de arquivos. Também `childfilecount:` |
| `quantaspastas:>10` | só pela de pastas. Também `childfoldercount:` |
| `vazia:` | as que não têm nada. Também `empty:` |

## Repetidos

Valem dentro do resto da busca, e só para arquivos: `repetidos: ext:jpg` compara só as fotos.

| Escrevendo | Acha |
|---|---|
| `repetidos:` | os que têm outro com o mesmo nome e tamanho. Também `repeated:` |
| `dupe:` | o mesmo, só pelo nome, como no Everything |
| `repetidos:tamanho;ext` | iguais em cada coisa da lista: `nome`, `parte` (o nome sem a extensão), `ext`, `tamanho` e `data`. Em inglês, `name`, `namepart`, `ext`, `size` e `dm` |
| `sizedupe:`, `namepartdupe:`, `dmdupe:` | o mesmo com uma coisa só, como no Everything |

## Quantos aparecem

| Escrevendo | Acha |
|---|---|
| `máximo:50` | só os primeiros da lista, na ordem em que ela está. Também `limite:`, `count:` e `maxcount:` |
