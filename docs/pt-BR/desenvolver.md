# Para desenvolver

O exemplo `folder` faz o papel do serviço com uma pasta comum, sem administrador. Com o Snout instalado, pare antes o serviço `snout`, porque os dois usam o mesmo canal:

```powershell
cargo run --example folder -- C:\alguma\pasta
cargo run
```

Na versão de desenvolvimento, `SNOUT_THEME=light` ou `dark` e `SNOUT_LANGUAGE=en` mostram o outro tema e o outro idioma sem mexer no Windows, `SNOUT_THEME` também aceita `aquatic`, `desert`, `dusk` e `night`, com as cores dos temas de contraste do Windows 11, `SNOUT_SCALE=150` mostra tudo como num monitor a 150%, e `SNOUT_DESKTOP` diz em que pasta criar os atalhos, para não encher a área de trabalho.

O motor também funciona pela linha de comando, com `index`, `search` e `watch`. `cargo run --release --bin snout-service` mostra como usar cada um.

## Testes

```powershell
cargo test
```

Para conferir tudo de uma vez, há um comando só. Ele passa pela formatação, pelos avisos do compilador e pelas suítes do Windows e do Linux, que rodam ao mesmo tempo:

```powershell
powershell -ExecutionPolicy Bypass -File check.ps1
```

A parte do Linux roda dentro do WSL, numa cópia no disco do Linux. Esse Linux precisa ter o Rust, o Git, o rsync, as bibliotecas de [docs/pt-BR/linux.md](linux.md#instalar) e uma conta que não seja a root. Sem WSL, `-WindowsOnly` confere só este lado, e num computador com Linux o comando é `sh check.sh`. A primeira vez demora mais, porque compila tudo.

O Git pode chamar esse comando antes de cada push e recusar o push se algo falhar. Isso se liga em cada cópia do repositório:

```powershell
git config core.hooksPath .githooks
```

Um push que só traz imagens passa direto, e também aquele cujos arquivos já passaram. Se um arquivo ficou fora do commit, o push para e diz qual. `git push --no-verify` pula a conferência.

O principal é uma simulação: um disco falso muda ao acaso (cria, move, faz hard link, apaga com o arquivo em uso, reaproveita registros) e o motor acompanha pelo diário, sempre atrasado como na vida real. No fim, a lista, os tamanhos, as datas, as buscas, os filtros, os limites de tamanho, as quatro datas, os atributos, a soma do rodapé e as dez ordens têm de bater com uma conferência direta. Os curingas, o `|`, o `!`, os grupos, o `ext:` e as expressões entram em buscas montadas ao acaso, com até três exigências de até três opções cada, e cada termo tem a sua conferência direta. `SNOUT_SEEDS=1000` com `cargo test --release` faz uma varredura longa. O motor de expressões também é comparado com o jeito lento de casar uma expressão, em milhares delas montadas ao acaso.

O mesmo disco falso testa o serviço, com a conversa passando por um pipe de verdade: várias janelas ao mesmo tempo, disco com defeito, diário perdido, índice estragado e o serviço caindo e voltando com a janela aberta. Também é nele que a seleção é cobrada: depois de cada mudança, todo item selecionado tem de ser o mesmo arquivo de antes, e quem só trocou de nome ou de pasta tem de continuar lá. Do lado da janela, milhares de teclas e cliques ao acaso num controle de lista de verdade conferem se ela sabe o que está marcado.

O mesmo disco falso também faz o papel do que não tem diário: ele muda ao acaso, é relido inteiro e comparado com o índice, entra e sai enquanto o outro segue em dia, e o resultado passa pela mesma conferência direta. A rede é testada com duas pessoas ligadas ao mesmo serviço: o que uma pôs não pode aparecer para a outra em busca nenhuma, uma lista estragada não derruba a que já valia, e religar o serviço não perde nada.

A leitura do conteúdo é testada com documentos de verdade, em cada codificação e com o texto cortado bem na divisa entre dois pedaços, e o processo preso é cobrado de fora: ele não pode gravar, abrir outro programa nem sobrar depois do fim. As propriedades são lidas de uma foto e de um som de verdade, por esse mesmo processo, e as somas são conferidas com os valores publicados de cada conta. A divisão da busca entre o serviço e quem abre os arquivos também entra na simulação: buscas montadas ao acaso, com grupos, `|`, `!` e jeitos de comparar, têm de achar divididas o mesmo que achariam inteiras, ou ser recusadas.

Renomear vários é testado com arquivos de verdade: dois que trocam de nome entre si, uma fila em que cada um fica com o nome do seguinte, e um arquivo preso no meio, que tem de fazer todos os outros voltarem. O nome ocupado é testado na ida e na volta, com arquivo e com pasta, e num caminho de mais de 260 letras, conferindo o conteúdo dos dois. Num caminho `\\localhost`, e com outro programa criando o arquivo durante a troca, foi conferido à mão, 300 vezes em cada lugar.

O `snout-cli` é testado de fora, o programa inteiro conversando com um serviço de faz de conta sobre uma pasta criada na hora: o que ele escreve em cada formato, o código com que termina e a busca que precisa abrir os arquivos. A mudança no PATH é feita numa chave de teste, e confere que o resto do valor fica como estava e que só sai o que o Snout pôs. O aviso que o Windows espalha depois dela não tem teste.

Uma lista guardada é escrita por ele e lida de volta sem o serviço e com um dos arquivos já apagado, e tem de responder igual. As datas são mudadas em arquivos de verdade, conferindo que só mudam as pedidas, e o texto delas é lido de volta em seis regiões.

A busca pelo navegador é testada com conexões de verdade, só neste computador: o que chega torto é recusado, um endereço de fora não lê nada, uma cópia que só existe na pasta de rede de alguém não aparece nem pela contagem dos repetidos, um nome de arquivo com código não vira código na página, e com senha nada aparece antes dela, e sem senha uma pasta de rede que está no índice não aparece de jeito nenhum. Atender outros aparelhos não foi testado, porque abriria a pergunta do firewall. Também ficaram para conferir à mão a escolha da lista na janela de abrir arquivo, o terminal que se abre na pasta e colar numa planilha a linha copiada.

A grade passa pelas mesmas teclas e cliques ao acaso, e as contas dela são comparadas com as do controle, porque é por elas que a janela sabe quais miniaturas pedir. As miniaturas são testadas com arquivos de verdade, e um teste num processo à parte confere que os ícones de 240 programas não ficam na memória.

A lista das mudanças recentes também sai do disco falso, e é comparada com o que alguém que soubesse de cor cada pasta contaria, inclusive depois de um registro apagado passar a ser de outra pasta. Duas pastas de verdade, uma aberta e uma que não deixa olhar dentro, conferem que a permissão perguntada é a da pessoa e não a do serviço.

O que cada conta vê também passa pelo disco falso, que dá permissões às pastas, muda essas permissões no meio de tudo e compara cada resposta com a lista filtrada pasta por pasta. As regras do Windows são conferidas em pastas de verdade criadas pelo teste, inclusive uma junção no lugar da pasta certa. À mão, em 31/12/2026, um serviço que tratava a minha conta como uma comum mostrou a ela 1.168.878 itens dos 1.208.888 do computador, e um programa que abriu as pastas uma por uma, sem administrador, achou os mesmos, fora três arquivos criados durante a comparação. Faltou ver com uma segunda conta de verdade. A página do navegador recusou o pedido de um processo do sistema e respondeu ao de um programa da própria conta aberto como administrador.

Tirar um disco, pôr de volta e ler tudo de novo também passam pelo disco falso, com alguém que é administrador e alguém que não é. Nos discos de verdade isso foi conferido à mão, com o serviço rodando num terminal: sem administrador o pedido voltou recusado, e com ele o D: saiu e voltou sem o C: ser relido.

O começo dos dias é conferido no fuso deste computador, um a cada três de 1995 a 2038, contra a data que o Windows mostra, porque com horário de verão a meia-noite pode nem existir. E toda data que a lista mostra, em cinco regiões, tem de achar o próprio arquivo quando copiada para a busca.

Os menus, os atalhos, as colunas, as preferências, o histórico, os favoritos e o menu do Explorer têm testes próprios. O do histórico escreve e apaga texto com um relógio falso, para conferir o que conta como busca. O dos favoritos enche a lista, muda nomes e ordem, estraga o registro e confere que nada se perdeu, nem uma linha gravada por outra versão. Outro confere que a memória usada por uma busca grande volta para o Windows. Os programas compilados também são conferidos, porque o ícone e a ficha de versão são montados byte a byte no `build.rs` e um erro ali não quebra a compilação. As pastas fora da busca entram na simulação do disco, contra uma conferência direta do caminho de cada item, e o processo que espera a combinação de teclas é aberto e fechado de verdade. Os atalhos também passam pelo processo deles, com outra pasta no lugar da área de trabalho. A dica do campo de busca é conferida ponto a ponto num campo de verdade, que recebe cliques, teclas e o mouse, porque ele se redesenha sozinho e já a apagou uma vez. O texto marcado passa pela mesma conferência: o azul do Windows não pode aparecer nem por um instante durante o arraste, e as letras não podem andar. O retângulo que se arrasta na lista também não pode ser azul. Outro teste recusa medida ou cor escrita direto em qualquer arquivo que desenhe, fora das regras do visual, e os botões, os campos e as caixas de marcar têm os estados conferidos: com o teclado, com o mouse, apertado e apagado, conforme o caso. Nos menus, os testes conferem que o texto continua dentro de cada linha, que nenhum ícone se repete no mesmo menu e que todos existem no Windows 10 e no 11.

As abas, os atalhos trocados, as pastas de favoritos, as sugestões e o limite de pasta têm a lógica testada à parte da janela, e a árvore de pastas também num controle de verdade. O uso de cada uma foi conferido por um roteiro que abre o Snout numa área de trabalho invisível, com o índice real: teclas, cliques, a borda puxada, a tela cheia, os menus chamados pelo Alt e o ícone numa barra de tarefas de mentira, com fotos no claro, no escuro e num tema de contraste. Na barra de verdade o ícone foi conferido com o mouse: a figura, o lugar dele, o menu, o clique que traz a janela e ele continuar lá com ela fechada. Na primeira vez a figura saiu em branco, como a de qualquer programa aberto naquele dia, porque o Explorer estava com 9.999 dos 10 mil objetos de desenho que o Windows permite. Com ele reiniciado ela apareceu. Para saber se era o Snout que os gastava, abri e fechei a janela 20 vezes, pus e tirei o ícone 15 e rodei a suíte inteira, e a conta do Explorer não subiu. Faltou ver tudo isso com um leitor de tela.

Os discos de verdade têm um teste que precisa de administrador, e por isso fica fora do `cargo test` comum. Ele cria um disco virtual com um pedaço em exFAT, um em FAT32 e um em NTFS, mexe nos três ao mesmo tempo, tira cada um e confere que o serviço não releu os discos do computador nem deixou nenhum preso:

```powershell
powershell -ExecutionPolicy Bypass -File tests\virtual-disk.ps1
```

Com `-refs` no fim, o disco virtual é um só, em ReFS, do jeito que o Windows 11 formata uma unidade de desenvolvimento. Foi ele que mostrou que um disco recém-formatado e sem nada dentro era tratado como um disco com defeito.

As pastas de rede foram conferidas à mão no programa instalado, com um caminho `\\localhost` deste mesmo computador: entrar, sumir, um arquivo novo aparecer no minuto seguinte, renomear pela janela e deixar de fora uma pasta de dentro. Um pendrive de verdade, com um pedaço em exFAT e outro em FAT, também foi conferido no programa instalado: as contagens bateram com as do Windows, um arquivo criado ou apagado por fora apareceu em até 2 segundos, um renomeado por fora levou 15, e com a janela aberta o Windows conseguiu reservar o disco, que é o que ele precisa para ejetar. Foi ejetando esse pendrive que apareceu que ele continuava na lista. A correção foi conferida com ele ainda encaixado, reiniciando o serviço, e o teste automático usa um aparelho de mentira para a mídia que sai com o serviço no ar. Faltou testar com outro computador na rede e com um servidor que cai no meio da leitura. O painel, a exportação e os repetidos foram vistos nos dois temas ou nos dois idiomas, e o painel também a 150%.

Ficam fora da suíte o acesso ao volume e o registro do serviço, que precisam de administrador, apertar a combinação de teclas, o seletor de pastas e o desenho das janelas. Copiar e mover pelo Explorer têm testes com arquivos de verdade, e o que envolve o seletor foi conferido à mão. Guardar uma planilha e uma lista, abrir a lista de volta e desistir de cada pergunta também. Copiar e mover foram vistos com um item, vários e 3 mil de uma vez, a mesma pasta, nomes repetidos, uma pasta para dentro dela mesma e o Snout fechado no meio de uma cópia de 6 GB. Faltou ver o pedido de administrador ao levar algo para uma pasta protegida, e o Ctrl+Z depois de uma cópia ou de um atalho. Os atalhos foram conferidos com um, seis e 300 itens, com o Snout fechado logo depois de pedir e com uma pasta que não aceita gravação. Os menus, os filtros, as buscas por tamanho e data, o histórico, os favoritos, renomear, excluir, recortar e as propriedades foram conferidos à mão numa pasta de demonstração, com um e com vários itens, e o visual nos dois temas e nos dois idiomas. A estrela e a seta do campo, e os botões, a lista e as caixas de marcar das opções, que acendem com o mouse em cima, foram vistos com o mouse de verdade nos dois temas. As linhas dos menus também, e neles foram conferidos as letras, as setas, Enter e Esc, um menu mais alto que o monitor, a troca de tema e de escala com a janela aberta e o que o Windows entrega a um leitor de tela, que é igual ao de antes. As telas também foram vistas a 125% e a 150%, e as páginas do instalador, com o andamento e o erro, num programa à parte que só fingia instalar. A tela de organizar os favoritos foi usada só pelo teclado e pelos botões, até esvaziar a lista, e aberta 25 vezes seguidas sem deixar memória para trás. As opções também foram conferidas, com o índice real, a combinação apertada com o Snout fechado e minimizado, e o instalador atualizando com ela em uso. Com o computador reiniciado, em 30/12/2026, a espera começou sozinha com o Windows. A grade foi conferida do mesmo jeito, também com arquivos aparecendo, mudando e sumindo com ela aberta. A caixa do "Abrir com", um leitor de tela e miniaturas de arquivos que estão só na nuvem não foram testados.

A espera pelo que muda num disco foi conferida à mão no C: e no D:, porque abrir um volume pede administrador: arquivos criados e apagados cronometrados na janela de verdade, 5 mil criados seguidos, e os dois discos largados quando a última janela fecha. O resto fica com os discos simulados. Ejetar um disco externo com esta versão ainda não foi testado. O que os testes conferem é que um disco desses não é escolhido para ficar aberto.

A versão com os três programas entrou por cima da anterior em 29/12/2026, em silêncio, e o que a pessoa tinha escolhido continuou lá. As outras partes da instalação foram conferidas à mão um dia antes, pela janela e em silêncio: instalar, atualizar com o serviço no ar, remover com a busca aberta sem deixar pasta, atalho nem registro, e derrubar o serviço para ver o Windows religá-lo em 5 segundos. Não foi testado responder "Não" ao pedido de administrador, que o Windows daqui está configurado para não fazer, nem um monitor com outra escala. O acesso ao volume é conferido por um comparador, com o Everything aberto. Num terminal de administrador:

```powershell
cargo run --release --bin snout-service -- index C:\index.snout C D
cargo run --release --example compare -- all C:\index.snout
```

Ele confere item por item, cria e apaga arquivos numa pasta de teste ao lado do índice e compara o índice acompanhado com uma leitura nova do disco. Quando os dois programas discordam, quem decide é o próprio Windows. Com `searches` no lugar de `all` ele confere só as buscas. As 55 da lista e outras 43, com expressões, grupos, jeitos de comparar, `contém:`, `pai:`, profundidade e contagens, acharam os mesmos itens nos dois, com três exceções. A maior são os itens que o Everything ainda mostrava e já não existiam. Outra são tamanhos e datas que ele não tinha atualizado: uns cem arquivos que para ele estavam vazios têm no disco o tamanho que o Snout diz. A última são os tipos, porque as listas de extensões não são as mesmas, e para ele um `.ts` de código é vídeo. As buscas por atributo e por data de criação não foram comparadas, porque ele não respondeu em 10 segundos à primeira delas.
