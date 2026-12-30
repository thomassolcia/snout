# As regras do visual

O Snout desenha a própria janela, então nada impede que cada tela saia com uma margem, um canto e um tom diferentes. Foi o que começou a acontecer quando as telas passaram de uma para cinco. Este documento diz como as coisas devem parecer e por quê. Os números moram em [`src/design.rs`](../../src/design.rs) e as cores em [`src/theme.rs`](../../src/theme.rs), e um teste recusa medida ou cor escrita direto em qualquer arquivo que desenhe.

O tema é o do Windows ou o que a pessoa escolher em Opções, e vale para o Snout inteiro, com os menus e as barras de rolagem que o Windows desenha. O alto contraste passa na frente da escolha.

As regras valem para a janela principal, os menus, a ajuda, Opções, Organizar favoritos, Atalhos de teclado, Mudanças recentes, Discos na busca, os avisos e o instalador. O desenho de cada parte também é um só, o `Brush` de [`src/paint.rs`](../../src/paint.rs), para uma tela não ficar com um botão um pouco diferente do da outra. No Linux quem desenha é outro `Brush`, o de [`src/bin/snout/linux/brush.rs`](../../src/bin/snout/linux/brush.rs), com as mesmas medidas e cores e o mesmo teste. Arquivo novo que desenhe entra na lista do teste (`FOLLOWERS`). A exceção é o submenu "Mais opções do Windows", explicada mais abaixo.

## Uma cor só chama atenção

O âmbar marca onde a pessoa está e o que ela escolheu: o traço do campo em que se escreve, a barra da linha escolhida, a estrela de uma busca guardada, a marca do que está valendo num menu, o botão principal de uma tela. Se ele aparecer em qualquer outro lugar, deixa de dizer isso. A seta de ordenação, a lupa e os filtros usam as cores de texto.

Cada tela tem um botão principal só, em âmbar: o que se espera que a pessoa aperte para sair dali. Em Opções, em Organizar favoritos, em Mudanças recentes e em Discos na busca ele é o "Fechar", porque ali cada mudança já vale na hora, e na ajuda também. Num aviso com um botão só, é esse. Os outros botões têm apenas o contorno.

O grifo do trecho encontrado é o caso mais delicado, porque se repete em todas as linhas. Por isso ele é um fundo fraco com a letra mais viva, e não o âmbar cheio.

| Nome | Escuro | Claro | Para quê |
|---|---|---|---|
| `back` | `#1B1A18` | `#FBF9F5` | fundo da janela |
| `field` | `#282622` | `#FFFFFF` | fundo do que recebe texto |
| `text`, `muted` | `#ECE9E3`, `#A59F94` | `#26231E`, `#6B6458` | o que se lê primeiro, e o resto |
| `line` | `#38352F` | `#E2DCCF` | contornos e divisões |
| `accent` | `#F2B33D` | `#B57808` | foco e escolha |
| `stripe` | `#22201D` | `#F7F4EC` | uma linha da lista sim, outra não, para quem liga as linhas alternadas |
| `hover` | `#282622` | `#F5F0E6` | sob o mouse, no meio do caminho entre o fundo e o escolhido |
| `chosen` | `#35322C` | `#EEE5D3` | escolhido, botão aceso, ou a linha apontada num menu |
| `mark`, `on_mark` | `#4D3D1E`, `#FFD98C` | `#FFE7B8`, `#5E3D00` | trecho encontrado |
| `select`, `on_select` | `#5A4722`, `#FFFFFF` | `#FFE1A6`, `#26231E` | texto marcado num campo ou no painel |

Todo texto tem contraste de pelo menos 4,5 com o fundo em que aparece, e isso também é conferido por teste. No alto contraste do Windows as cores são as que a pessoa escolheu, e o que cabe a nós é só não juntar duas que não foram feitas uma para a outra. Um teste confere isso com os quatro temas de contraste que vêm no Windows 11.

Como lá não há um tom entre o fundo e o escolhido, quem mostra o mouse e o teclado é o contorno. A linha sob o mouse ganha um da cor do texto, e o campo e a caixa de marcar, um da cor de destaque. O do teclado é da cor de destaque e, em cima de algo já pintado com ela, passa para dentro, com a cor da letra. Um botão sob o mouse usa as duas cores do escolhido trocadas de lugar, porque pintado como o escolhido ele passaria pelo principal, que está ao lado. O trilho da barra de andamento vira um fio, para o pedaço que anda aparecer. O que está apagado usa a cor que o Windows reserva para isso.

O que se marca com o mouse é desenhado pelo Windows, no azul dele: o texto de um campo e o retângulo que se arrasta na lista. Pintar por cima não resolve, porque o azul chega à tela antes e pisca a cada passo do mouse. A cor é trocada onde as bibliotecas do Windows a perguntam, só dentro do Snout, em `window/highlight.rs`. O texto usa `select`, e o retângulo usa `accent`, no contorno e, transparente, no recheio. Um controle novo do Windows já nasce com essas cores, sem mais nada a fazer.

## Espaços e alturas

Os espaços andam de quatro em quatro, em pixels de uma tela a 100%.

| Nome | Valor | Onde |
|---|---|---|
| `TIGHT` | 4 | entre vizinhos do mesmo grupo |
| `SMALL` | 8 | dentro de um componente, e entre um e outro |
| `MARGIN` | 12 | da borda da janela até o conteúdo |
| `LARGE` | 16 | entre blocos |
| `EDGE` | 24 | da borda de uma tela ou aviso até o conteúdo |
| `ROW` | 28 | linha de qualquer lista ou menu, filtro, caixa de marcar e rodapé |
| `FIELD` | 38 | campo de busca |
| `BUTTON`, `BUTTON_WIDTH` | 34, 112 | botão com texto, e a altura do campo ao lado dele |
| `PANE`, `PANE_LEAST` | 320, 200 | largura do painel ao lado da lista, a de quem nunca mexeu nela e a menor |
| `TREE_WIDE`, `TREE_LEAST` | 240, 160 | o mesmo para o painel de pastas, do outro lado |
| `INDENT` | 18 | de um nível de pastas para o seguinte |
| `LIST_LEAST` | 320 | o que os dois painéis têm de deixar para a lista |
| `PARTS_WIDE` | 168 | a lista das partes em Opções |
| `TAB_WIDE` | 200 | uma aba, enquanto houver lugar para todas |
| `HINTS_WIDE` | 440 | a lista das buscas sugeridas |
| `SHORTCUTS_WIDE`, `COMMAND_WIDE` | 720, 260 | a tela dos atalhos, e nela a coluna dos nomes |
| `PANE_ICON` | 96 | o ícone no painel, quando não há o que mostrar |
| `HEAD`, `TITLE`, `LINE` | 36, 28, 24 | título de um aviso, título de uma parte da tela, linha de texto |

A linha da lista tem 28 porque a janela serve para ver muitos resultados de uma vez. Deixá-la mais alta ficaria mais bonito numa foto e pior no uso. Quem precisa de letra maior aumenta a da lista, com Ctrl e a roda do mouse, e aí a linha cresce na mesma proporção e nunca fica menor que o ícone. O campo, os filtros, os menus e o rodapé não mudam com ela.

As linhas alternadas têm o mesmo canto e a mesma folga da linha escolhida, para o mouse e a escolha só trocarem a cor do que já está ali. O tom fica entre o fundo e o `hover`, e por isso é bem fraco. No alto contraste não há um tom sobrando, e as linhas ficam iguais.

A barra de filtros, a de menus e o rodapé podem ser escondidos, e a lista fica com o lugar deles. O que some tem outro caminho: o Alt mostra os menus enquanto estiverem em uso, e o rodapé volta sozinho enquanto houver um aviso nele. Na tela cheia não há barra de menus, porque sem a moldura da janela o Windows a desenha clara em qualquer tema. O Alt abre ali os mesmos menus embaixo do campo, num só.

Numa tela, cada parte começa onde a de cima acaba: as posições são somas dessas medidas, e a altura da janela é o que sobra da conta. Mudar uma medida move o resto junto.

O fundo `field` é só do que recebe texto. Listas e botões ficam sobre o fundo da janela, com um contorno em volta, e por isso o mouse em cima deles aparece com o mesmo tom em toda parte.

Opções é dividida em partes, com a lista delas à esquerda (`PARTS_WIDE`), porque tudo numa folha só não caberia num monitor pequeno. Uma opção nova entra na parte do assunto dela, num bloco com título: caixas de marcar, uma por linha, para o que se liga e desliga, e bolinhas lado a lado para uma escolha entre até quatro coisas. Toda caixa e toda bolinha também está num menu, e um teste confere.

O que não cabe num bloco ganha uma tela própria, que Opções abre por um botão ao lado de uma linha que diz o que há nela. É o caso dos atalhos de teclado: a lista em cima, com um campo para procurar, e embaixo o que se muda no comando escolhido. Na lista, a tecla que a pessoa escolheu fica na cor do texto, e a de fábrica, apagada, para se ver de relance o que mudou.

O campo que recebe uma combinação de teclas parece um de texto, mas é um botão por dentro (`press.rs`). Enter, Tab e Esc sozinhos continuam andando pela tela, senão quem só usa o teclado não sairia dele. Uma escolha que tira a tecla de outro comando não abre um aviso: a linha de baixo diz de quem ela é, e apertar de novo confirma.

As telas mais altas são a de Opções e a ajuda, e elas precisam caber num monitor de 1080 linhas a 150%, já sem a barra de tarefas e o título. A de Opções recusa compilar se passar disso, e na ajuda, que muda de altura com os exemplos, quem confere é um teste. Uma tela abre no meio da janela do Snout, mas nunca passa da borda do monitor.

O painel ao lado da lista fica sobre o fundo da janela, separado só por uma linha. O arquivo é o que importa ali: o nome vem embaixo, na cor do texto, e o resto dos dados, apagado.

O painel de pastas é a mesma coisa do lado esquerdo. As linhas têm a altura e as cores das da lista, mas com os símbolos dos menus no lugar dos ícones coloridos, para o olho ir primeiro aos arquivos. A pasta marcada é sempre a que está escrita no campo. Se ela não existe, ou se o que está escrito não é uma pasta, nenhuma linha fica marcada.

As abas ficam em cima do campo de busca, porque tudo o que está abaixo muda com elas, e só aparecem quando há mais de uma. A da frente usa `chosen`, como o filtro marcado, e o botão de fechar só existe nela e na que está sob o mouse. Quando faltam lugares elas encolhem por igual, sem setas de rolar. O texto encosta na esquerda, e não no meio como nos filtros, para o começo da busca nunca sumir.

## Cantos e traços

O que se clica ou se escolhe tem canto de 6. Um botão dentro de outro componente tem 4, para as duas curvas não brigarem. O grifo acompanha o tamanho da letra. O contorno tem 1, o traço do campo em que se escreve tem 2 e a barra do que está escolhido tem 3.

O GDI só faz canto redondo serrilhado, e trazer outra biblioteca de desenho custaria memória. Os quatro cantos são calculados ponto a ponto em `paint::Round`.

## Exemplos

O que a pessoa pode escrever na busca aparece dentro de um contorno, na cor do texto, e o que aquilo acha vem ao lado, apagado e sempre na mesma coluna. Sem o contorno não dá para saber onde o exemplo acaba e a explicação começa. Eles ficam em grupos pelo que se quer fazer, não pelo tipo de comando, e uma explicação não esconde outro comando no meio da frase: se ele importa, ganha a própria linha.

Clicar num exemplo faz a busca. Cada um precisa achar exatamente o que a explicação diz, e um teste confere isso num disco de mentira, nos dois idiomas.

## Letras e símbolos

A letra é a que a pessoa escolheu no Windows, e no campo de busca ela aparece um quarto maior. Nas telas e nos avisos ela é um sexto maior, porque ali se lê uma frase e não uma lista. Os símbolos vêm da fonte do próprio sistema: Segoe Fluent Icons no Windows 11 e Segoe MDL2 Assets no 10, que tem os mesmos números. Símbolo novo entra em `design.rs` com um nome.

## Menus

Cada linha continua sendo uma linha de menu do Windows, com o texto dentro. É ele que cuida do teclado, das letras sublinhadas, dos submenus e do que um leitor de tela recebe, e nós só pintamos. A janela do menu também é dele, então a moldura e as setas de um menu que não cabe no monitor são desenhadas quando ele avisa, em [`popup.rs`](../../src/bin/snout/window/popup.rs). No Windows 11 os cantos dela são os do sistema.

Da esquerda para a direita vêm a marca do que está valendo, o ícone, o texto e o atalho. Cada menu só tem as colunas que usa, e nelas uma linha sem nada guarda o lugar, para os textos ficarem alinhados. A bolinha é de uma escolha entre várias, e o visto, do que se liga e desliga.

O ícone serve para achar o comando sem ler. Num menu, ou todas as linhas têm um, ou nenhuma tem: até 28/12/2026 as que não tinham um símbolo óbvio ficavam sem, e no meio das outras isso parecia defeito. Quem não tem nenhum são os menus só de escolhas, como as colunas, a ordem e o histórico, porque ali o que se procura é a marca do que está valendo. Dois comandos do mesmo menu nunca têm o mesmo, e os testes conferem as duas regras e se todos os símbolos existem nas duas fontes do Windows. No alto contraste nenhum menu tem ícone, porque ali quem desenha é o Windows, com as cores da pessoa.

A linha apontada usa `chosen`, e não `hover`, porque num menu o mouse e o teclado movem a mesma marca, e quem usa o teclado precisa vê-la de longe. Uma linha apagada não muda de cor, e só ganha o contorno âmbar quando é o teclado que está nela.

Um campo de texto do Windows nasce com o menu cinza dele. Campo novo recebe o nosso com `give_menu`, em `window/typing.rs`, e um que só mostra o texto fica com copiar e selecionar tudo, porque o resto estaria sempre apagado.

"Mais opções do Windows" fica com o desenho do Windows. O que há ali é posto pelo Explorer e por outros programas, às vezes com desenho próprio, e pintar por cima misturaria os dois.

As buscas sugeridas embaixo do campo têm o desenho de um menu, com o relógio na coluna da lupa e o texto na coluna do que se digita. A linha apontada também usa `chosen`. Elas não ocupam a largura do campo inteiro, porque estão na frente dos resultados, e é neles que a pessoa está de olho.

Numa lista com pastas, como a de Organizar favoritos, a pasta é uma linha comum com o símbolo na frente, e o que está nela começa onde começa o nome dela. Quem não enxerga o recuo ouve o nome da pasta no fim da linha.

O menu do ícone perto do relógio é igual aos da janela, feito com a mesma folha (`Sheet`, em `popup.rs`), e a linha que o clique no ícone faria vem em negrito.

## Estados

Tudo o que se clica responde ao mouse antes do clique, com um fundo (`hover` ou, dentro do campo, `chosen`). O botão principal escurece um pouco, e mais quando apertado. O que está apagado não responde, e o contorno dele quase some. Um botão que abriu um menu continua aceso até o menu fechar. O contorno âmbar de foco só aparece quando a cor da linha não basta para dizer onde o teclado está. Num botão ele tem 2, porque o contorno comum já tem 1, e no botão principal vai por dentro e escuro, porque âmbar sobre âmbar não se vê.

A área que aceita o clique pode ser maior que o desenho: a estrela e a seta do campo têm 30 de lado, mas valem na altura toda dele.