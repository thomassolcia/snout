# O Snout no Linux

São três programas: o serviço, que mantém o índice em dia, a janela e o `snout-cli`, que busca pelo terminal.

![A janela do Snout no Linux, com o menu de um arquivo aberto](janela-linux.png)

```
$ snout-cli -path /usr ext:service ssh
/usr/lib/systemd/user/ssh-agent.service
/usr/lib/systemd/user/graphical-session-pre.target.wants/ssh-agent.service
```

A linguagem de busca é [a mesma do Windows](busca.md), com `/` no lugar de `\`. Uma pasta escrita inteira, da primeira à última barra, vale só por ela: `/home/ana/Fotos/ praia` procura ali dentro, e `Fotos/ praia` em toda pasta com o nome terminado assim. `snout-cli -help` mostra as opções.

## Instalar

Ainda não há pacote pronto para baixar. Para gerar um é preciso o Rust estável e, no Ubuntu ou no Debian, isto:

```bash
sudo apt install build-essential pkg-config dpkg-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev libpng-dev libxkbcommon-dev
sh package.sh
```

Saem dois arquivos, um de 1,7 MB e outro de 3,2. O `.deb` é para Ubuntu, Debian, Mint e parecidos:

```bash
sudo apt install ./snout_0.1.0_amd64.deb
```

O `.tar.gz` é para os outros, desde que usem o systemd. Ele traz um `install.sh`, que também serve para atualizar e remover:

```bash
sudo sh install.sh
sudo sh install.sh remove
```

O serviço já começa a ler os discos, e em alguns segundos o Snout está no menu de programas. O pacote serve para o sistema em que foi gerado e para os mais novos que ele. Gerado num Ubuntu 22.04, ele abre em qualquer Linux de 2022 para cá.

![O Snout aberto pelo menu do GNOME, com o ícone na barra](gnome-linux.png)

`sudo apt remove snout` tira o programa e deixa o índice e a lista do que mudou, em `/var/lib/snout`, como é costume no Debian. `sudo apt purge snout` tira os dois, e o `install.sh remove` também, para quem instalou pelo `.tar.gz`. O que cada pessoa escolheu na janela fica na pasta dela, em `~/.config/snout`, até ela mesma apagar.

## Como funciona

O índice, a busca e a conversa com quem pergunta são o mesmo código do Windows, explicado em [Como funciona](como-funciona.md). Muda de onde os arquivos vêm.

O Linux não tem uma tabela única como a do NTFS, então o serviço abre pasta por pasta, com várias leituras ao mesmo tempo. Também não há um diário que sobreviva a desligar o computador. O sistema avisa o que muda num disco inteiro, por um recurso chamado `fanotify`, mas só enquanto alguém está ouvindo. Por isso, ao ligar, o serviço já responde com o índice antigo e enquanto isso compara tudo com o disco. É também esse aviso que faz um arquivo novo aparecer na hora na janela aberta. Uma conta comum só recebe o que é de pasta que ela pode abrir.

Como no Windows, um aviso só diz para onde olhar, e o que vai para o índice é o que o disco responde na hora. Num pendrive em FAT32 isso não basta: para ele `foto` e `Foto` são o mesmo nome, e o aviso traz o nome como alguém o digitou. Nesses discos o serviço confere na pasta como o nome está escrito.

Entram os discos de verdade, os pendrives e a pasta temporária. Ficam de fora o que o sistema inventa, como `/proc`, as pastas de rede, os pacotes do snap e o que já aparece em outro lugar por estar montado duas vezes. Arquivo > Discos na busca mostra os que entraram.

Dali também se tira um disco inteiro do índice, se põe de volta e se manda ler todos de novo, como [no Windows](recursos.md#opções). O índice é um só para todas as contas, então o que muda ali muda para todos, e só um administrador pode. Quem pede a senha é o próprio sistema, pelo `pkexec`. Onde não há quem a peça, o Snout copia o comando para colar num terminal, que é este:

```bash
sudo /usr/lib/snout/snout-service leave-out /media/ana/HD
```

`take-in` o põe de volta, `rebuild` lê tudo de novo e `disks` mostra a lista. A escolha fica em `/var/lib/snout/left-out`, pelo número que o disco ganhou ao ser formatado, então vale também quando ele for ligado de novo em outra pasta.

O serviço roda como administrador, e do que um administrador pode ele só guarda quatro coisas: entrar em qualquer pasta, não mudar a data de acesso do que lê, receber os avisos do disco e olhar uma pasta como outra conta olharia. A conversa passa por um soquete em `/run/snout`, que não existe para outra máquina. O índice e a lista do que mudou, só o administrador lê.

### O que cada conta vê

A busca só mostra o que a pessoa acharia abrindo as pastas uma por uma. Se ela não pode listar uma pasta ou passar por ela, nada do que há lá dentro aparece, em nenhum tipo de busca: nem pelo nome, nem com `contém:`, nem entre os `repetidos:`. A pasta fechada continua na lista, porque quem abre a de cima já vê o nome dela. O administrador vê tudo.

O índice só anota quais pastas não são abertas a todos, que costumam ser poucas. Quem decide se uma conta pode abrir cada uma é o próprio Linux: uma parte do serviço passa a agir como aquela conta, com os grupos dela, e tenta. Por isso valem também os grupos e as permissões dadas a uma pessoa só, e uma pasta que se fecha ou troca de dono some da lista de quem não pode mais abri-la. Perguntar isso custa cerca de 1 ms, uma vez a cada janela e de novo quando uma dessas pastas muda. Com 20 mil pastas fechadas foram 55 ms.

O que está na Lixeira não aparece para ninguém, nem para o administrador. A pasta dela aparece, e o que há lá se vê no gerenciador de arquivos. Vale a Lixeira de cada pessoa e a dos outros discos e pendrives.

### A janela

Ela pinta cada ponto e fala direto com o sistema de janelas, como no Windows. As medidas, as cores e os textos são os mesmos, e saem dos mesmos arquivos ([design](design.md)). O que muda é quem fala com o sistema: `src/bin/snout/linux`.

O Linux tem dois sistemas de janelas, o Wayland, dos atuais, e o X11, o de antes. O Snout usa o que estiver no ar. As letras são desenhadas pelo FreeType e o HarfBuzz, que todo Linux com janelas já tem, as imagens são lidas pela libpng, de que o próprio FreeType precisa, e o desenho do teclado vem do xkbcommon. Fora isso não há biblioteca nenhuma.

Isso foi decidido com dois protótipos, um com desenho próprio e outro com o GTK 4, a biblioteca de janelas do GNOME, medidos do mesmo jeito:

| | Próprio | GTK 4 |
|---|---|---|
| Memória só dele, ao abrir | 0,9 MB | 20 MB |
| Memória só dele, depois de usar | 1,0 MB | 29 MB |
| Do comando até a janela aparecer cheia | 12 ms | 88 ms |
| Da tecla até o resultado desenhado | 9 ms | 25 a 28 ms |
| Processador para rolar, buscar, filtrar e ordenar | 120 ms | 1.170 ms |

O preço é ter de fazer aqui o que o GTK já traz: menus, copiar e colar, leitor de tela e X11. A janela pronta, com os menus e o resto, gasta o mesmo que o protótipo:

| | Wayland | X11 |
|---|---|---|
| Memória só dela | 1,0 MB | 1,1 a 1,3 MB |
| O desenho da janela, que o sistema também usa | 1,4 a 2,8 MB | 1,4 MB |
| Tudo o que ela ocupa, com a parte dela nas bibliotecas | até 7,5 MB | 6,2 MB |
| Do comando até a janela aparecer cheia | 13 ms | 15 ms |
| Da tecla até o resultado desenhado | 10 ms | 10 ms |

Quem não vê a tela usa a janela pelo leitor de tela do sistema, como o Orca. Ela diz o nome de cada parte, o que está escolhido, o total de cada busca quando a pessoa para de escrever, e o arquivo que as setas escolhem sem o cursor sair do campo. O leitor também pode escrever no campo e acionar qualquer coisa. Toda essa conversa só existe quando há um leitor ligado: sem ele a janela não abre nem a conexão, e a memória continua a mesma. Com o Orca lendo, ela passa de 0,9 para 1,2 MB.

As [abas](recursos.md#abas-e-janelas), o [painel de pastas](recursos.md#painel-de-pastas), as [Opções](recursos.md#opções), a tela que organiza os [favoritos](recursos.md#favoritos), [as colunas com o que cada arquivo diz de si](recursos.md#o-que-o-arquivo-diz-de-si), [exportar a lista](recursos.md#exportar-a-lista) e [trocar os atalhos](recursos.md#atalhos-de-teclado) são iguais aos do Windows, com as mesmas teclas. O painel de pastas começa pela pasta da pessoa, e só depois vêm os discos. Cada janela é um processo, então fechar uma nunca mexe na outra, e o que se muda numa vale nas outras assim que elas vêm para a frente. Três abas e o painel aberto levam a memória só dela a 1,1 MB.

![Três abas, o painel de pastas aberto e a busca presa a uma pasta](pastas-linux.png)

Excluir manda para a Lixeira que os outros programas do Linux também usam, então o gerenciador de arquivos mostra o que foi e devolve ao lugar. Num pendrive ela fica no próprio pendrive. Se o disco não tem uma que esta conta possa usar, ou se o item já está nela, o Snout oferece excluir de vez, e excluir de vez sempre pergunta antes. Uma pasta que tem outro disco montado dentro não é excluída, porque o que está no disco iria junto.

O nome é trocado na própria lista, com F2, e nunca passa por cima de um item que já existe. Enquanto alguém escreve a lista não se mexe. Com vários itens, F2 abre a mesma tela do Windows, com o antes e o depois de cada um e as mesmas partes no modelo ([Renomear vários](recursos.md#renomear-vários)). Como lá, ou todos trocam de nome ou nenhum troca.

"Copiar para" e "Mover para" perguntam a pasta na janela do próprio ambiente, a do GNOME ou a do KDE. Num ambiente que não tem nenhuma, o Snout pede para escrever o caminho. Quando já existe um item com o mesmo nome no destino, ele pergunta se guarda os dois ou se troca, e o que é trocado vai para a Lixeira. Entre dois discos, mover é copiar e só depois apagar, e o original só sai quando a cópia ficou inteira. O andamento aparece no rodapé. Fechar a janela no meio não deixa nada pela metade: ela some, e o programa termina o que começou.

"Abrir com" mostra primeiro os programas que conhecem aquele tipo de arquivo, com o de sempre na frente, e depois os outros. "Mudar as datas" troca a de modificação e a de abertura. A de criação aparece na lista, mas no Linux nenhum programa pode mudá-la.

Ctrl+J, ou o fim do menu Pesquisar, mostra [o que mudou por último](#o-que-mudou-por-último).

Arrastar um item pelo nome, ou qualquer parte de uma linha que já estava escolhida, leva os arquivos para outro programa. Arrastar a partir de qualquer outro lugar desenha o retângulo, que escolhe o que toca. Com Shift ele soma ao que já estava escolhido, e com Ctrl inverte. O arraste sempre oferece uma cópia. Para mover existem o "Mover para" e o recortar, em que não há como errar por soltar o mouse no lugar errado.

Em Pesquisar > Pastas fora da busca ficam as pastas que a pessoa não quer ver nos resultados. Elas continuam no disco e no índice, então tirar uma da lista a traz de volta na hora. O `snout-cli` segue a mesma lista, e com `-all` mostra tudo. Aqui as maiúsculas contam, e um atalho para uma pasta vale pela pasta de verdade.

A lista também vira uma grade de miniaturas, em três tamanhos, e o painel ao lado mostra a imagem, a primeira página do PDF, um quadro do vídeo ou o começo do texto do arquivo escolhido.

![A grade de miniaturas com o painel de visualização aberto](grade-linux.png)

O Snout não sabe abrir JPEG nem vídeo. Ele usa a pasta de miniaturas que os programas do Linux já dividem, em `~/.cache/thumbnails`: a que o gerenciador de arquivos fez serve para ele, e a que ele faz serve para os outros. Quando não há uma pronta, ele chama o programa que o sistema registrou para aquele tipo de arquivo. Um arquivo baixado da internet pode ter sido feito para enganar quem o abre, por isso esse programa roda sempre fechado numa caixa, com o bubblewrap: sem rede, sem os arquivos da pessoa e com 10 segundos para terminar. A caixa custa de 5 a 11 ms por imagem.

O que se copia no Linux continua com quem copiou, e não com o sistema. Se a janela for fechada depois de copiar, um pedaço do Snout de 0,8 MB fica no ar, sem janela, até outro programa copiar alguma coisa.

Com as miniaturas na tela a memória só dela vai de 0,9 para 1,3 MB nas médias e até 2,3 nas enormes. Trocando de arquivo com o painel aberto ela ficou em 1,9, com picos de 4,9 enquanto uma imagem é lida, e volta a 0,9 na lista.

O Snout conta quantas vezes cada item foi aberto por ele, para as colunas "Aberturas" e "Aberto em" e para buscas como `aberto:hoje`. A conta fica em `~/.config/snout/opened`, que só a pessoa lê, e no menu Pesquisar, em Histórico, dá para zerar ou parar de contar.

### Listas guardadas

As [listas do Everything](recursos.md#listas-guardadas) abrem por Ctrl+O ou por `snout -filelist hd.efu`, tanto as feitas aqui, com `/`, como as que vieram de um Windows, com `C:\`. Quem lê o arquivo e responde às buscas é o `snout-cli`, chamado por aquela janela, com 0,4 MB. O índice dela fica em `~/.cache/snout` e some quando a janela fecha.

### O que há dentro dos arquivos

`conteúdo:"nota fiscal"` e as propriedades, como `largura:>1920` ou `artista:caetano`, funcionam [como no Windows](recursos.md#texto-dentro-dos-arquivos), na janela e no `snout-cli`. O serviço não abre arquivo nenhum. Quem lê é um processo à parte, com a permissão de quem buscou e a menor prioridade, que termina junto com a leitura.

No Windows quem conhece cada formato é o próprio sistema. No Linux não há com quem contar, então o Snout lê ele mesmo quase tudo:

| | O que é lido |
|---|---|
| Texto | qualquer arquivo de texto, os documentos do Word, do Excel, do PowerPoint e do LibreOffice, os livros em EPUB, RTF e e-mails |
| Imagens | JPEG, PNG, GIF, WebP, BMP, TIFF, HEIC e AVIF, com o que a câmera anotou |
| Sons e vídeos | MP3, FLAC, Ogg, Opus, WAV, AIFF, M4A, MP4, MOV, MKV, WebM e AVI |
| PDF | o texto, o título, o autor e o número de páginas, pelo `pdftotext` e o `pdfinfo` |

Esses dois programas são do `poppler-utils`, que o `.deb` pede para instalar junto. Eles rodam na mesma caixa fechada das miniaturas. Sem eles, ou sem o bubblewrap, os PDF entram na conta dos que não puderam ser lidos, no rodapé.

### O que mudou por último

A lista é a mesma [do Windows](recursos.md#mudanças-recentes), com o mesmo campo e as mesmas teclas. O que muda é de onde ela vem. O NTFS guarda esse passado sozinho, e no Linux quem anota é o serviço, com o que ele já recebe do sistema para manter o índice em dia.

Ele lembra até 1.250 mudanças, das quais a tela mostra as mil mais novas. No máximo 250 são de pastas em que os programas mexem o tempo todo, para um registro que cresce não tomar o lugar do que a pessoa fez. Ao desligar, guarda tudo em `/var/lib/snout/latest.snout`, que só o administrador lê. O que aconteceu com o serviço desligado não aparece, e se o computador for desligado à força perde-se o que mudou desde que ele ligou.

Não entram o que durou menos de um minuto, os arquivos que um programa só salvou de novo e o que acontece dentro da Lixeira. Sem marcar a caixa, também ficam de fora `/usr`, `/var`, `/etc`, `/tmp`, `/opt`, `/boot` e `/snap` e tudo o que está escondido, com o nome começado por um ponto.

Cada conta vê só o que houve nas pastas que pode abrir, e quem confere isso é o Linux, na hora em que a lista é pedida. Quando uma pasta é apagada, o que o serviço sabia de dentro dela é esquecido, porque outra com o mesmo nome pode ser de outra pessoa.

### A tecla e o ícone

Em Exibir > Janela dá para escolher uma combinação que abre o Snout de qualquer lugar, mesmo fechado, e ligar o ícone perto do relógio. Se já houver uma janela aberta, ela vem para a frente em vez de abrir outra.

No Linux cada ambiente trata uma tecla dessas de um jeito, e o Snout segue o de cada um:

| | Quem guarda a tecla | Espera por ela |
|---|---|---|
| GNOME | o próprio GNOME, e ela aparece nas Configurações | ninguém |
| KDE no Wayland | o KDE, depois de perguntar numa tela dele | um processo do Snout |
| X11, em qualquer ambiente | o Snout | um processo do Snout |
| sway e outros sem essa parte | a pessoa, num atalho para `snout --call` | ninguém |

No sway, a linha do arquivo de configuração é `bindsym Ctrl+Alt+s exec snout --call`.

O processo que espera não tem janela e ocupa 0,4 MB só dele, ou de 1,1 a 2,3 MB com a parte dele nas bibliotecas. Ele também é quem mostra o ícone, e só existe para quem ligou uma das duas coisas. Quem não usa nenhuma continua sem nada rodando com a janela fechada.

Fechar a janela encerra o processo dela, como no Windows. Quem prefere encontrá-la como estava, com as abas e a busca, liga "Fechar guarda a janela no ícone": o X só esconde a última janela, e ela volta pelo ícone, pela tecla ou abrindo o Snout de novo. Escondida ela fica com cerca de 1 MB e não faz nada. A opção só acende para quem tem o ícone. Se na hora ele não estiver na tela, o X fecha de verdade, porque não haveria como trazer a janela de volta, e pelo mesmo motivo ela fecha se o ícone sumir depois. Arquivo > Sair sempre fecha.

### Pelo navegador

Arquivo > Busca pelo navegador liga [a mesma página do Windows](recursos.md#pelo-navegador), em `http://127.0.0.1:8321/`. Vem desligada. Quem atende é um processo na conta da pessoa, de 0,4 MB parado e até 0,7 depois de muitas páginas, que começa junto com a sessão. Duas contas do mesmo computador precisam de portas diferentes.

Sem senha, só a própria conta é atendida. No Linux dá para saber de quem é o programa que está pedindo, e responder a outra conta seria mostrar a ela os nomes das pastas que esta fecha. Com a opção de atender a rede a senha vale para todos, inclusive daqui. Em `~/.config/snout/web` fica só o resultado da conta feita com ela, e a senha não volta de lá.

## Medidas

Em 30/12/2026, num Ubuntu 26.04 dentro do Windows (WSL 2, num Ryzen 7 9800X3D), com 1.038.182 itens. Quase todos são arquivos vazios com os nomes, os tamanhos e as datas de um Windows em uso, para a conta ser parecida com a de [lá](medidas.md). Num computador só com Linux os tempos de disco vão ser outros.

| | |
|---|---|
| Memória privada, parado | 1,5 a 1,7 MB, e mais 0,2 a 0,3 com as mudanças recentes |
| Memória privada, logo depois de 300 mil arquivos mudarem | 31 MB, e em menos de 2 minutos 1,6 |
| Índice, que o Linux tira da memória quando precisa | 31 a 34 MB |
| Ler tudo do zero | 1,5 a 2,6 s, ou 13 s sem nada na memória |
| Comparar tudo ao ligar | cerca de 2 s |
| Busca, dentro do serviço | 3 a 6 ms |
| Busca, do comando até a resposta | 7 a 10 ms |
| Da letra digitada até a resposta do serviço | 5 a 7 ms, ou 1 a 4 com poucos milhares de itens restando |
| Arquivo novo aparecer na lista | 2 ms, ou até 1 s num disco que não dá avisos |
| A mesma busca pelo nome com o `find` | 1,6 s |
| Tamanho dos programas | 1,7 MB o serviço, 2,0 MB o `snout-cli` e 2,9 MB a janela |

A linha sobre digitação é de 31/12, com 893.996 itens num disco feito do mesmo jeito. A do arquivo novo é do mesmo dia, com 141 mil itens: a mediana de 36 arquivos criados e apagados, e nenhum passou de 3,1 ms. As duas não contam o desenho da lista. A versão da véspera levava de 6 a 8 ms por letra, restassem quantos itens fossem. Antes do aviso na hora, a janela só perguntava de um em um segundo, e o arquivo novo levava em média meio segundo. Com um programa criando e apagando arquivos sem parar e a janela aberta, o serviço e ela passaram de 1,4 a 1,8% de um núcleo para 3,7 a 5,0%. Com o disco quieto ficou em zero.

Durante a leitura completa, serviço e sistema juntos chegaram a 124 MB por alguns segundos.

Com esse mesmo disco, a lista do Snout e a do `find` foram iguais, item por item, também no tipo, no tamanho e na data. As únicas diferenças foram dois logs que o sistema mantém abertos. Elas também foram iguais depois de seis programas criarem, renomearem, moverem e apagarem arquivos ao mesmo tempo por 20 segundos, com o serviço derrubado no meio.

## Limites

O que o Snout faz no Windows ele faz aqui, menos isto:

- As pastas de rede não entram na busca, nem escolhidas uma a uma.
- Não há um "Pesquisar aqui" no botão direito do gerenciador de arquivos, porque cada um tem o seu jeito de aceitar isso.
- Uma busca pedida na linha de comando, como `snout praia`, sempre abre outra janela, mesmo com `-new-tab`.
- No Wayland nenhum programa pode se pôr sempre à frente dos outros, então essa linha fica apagada. A mesma escolha costuma estar no menu que abre com o botão direito no título da janela. No X11 ela funciona.
- "Limpar a busca ao fechar ou minimizar" não percebe quando quem minimiza é a barra de título do sistema, porque no Wayland o programa não fica sabendo. No GNOME a barra é do próprio Snout, e funciona.

Na tela de renomear vários, `<` e `>` marcam as partes do modelo, e por isso não dá para pôr um deles num nome, embora o Linux aceite. Trocando um nome só, dá. E uma pasta cujo nome não é texto, como os que vêm de sistemas antigos, não pode ficar fora da busca.

Também não escreve em línguas que montam a letra em várias teclas numa janelinha à parte, como o chinês e o japonês, e o texto da direita para a esquerda misturado com o nosso pode sair na ordem errada.

A miniatura depende dos programas que o sistema tem. Um tipo que nenhum deles conhece fica com o símbolo, e sem o bubblewrap só aparecem as que já estavam prontas. No painel, um PDF mostra só a primeira página, e um vídeo não diz quanto dura.

Nos documentos antigos do Office (`.doc`, `.xls`, `.ppt`) e nas mensagens do Outlook (`.msg`), o texto é procurado sem entender o formato. O que aparece na lista tem mesmo o texto, mas pode faltar algum. WMA, WMV, FLV, MPEG-TS, SVG e JPEG XL não dizem as propriedades deles, e `prop:` só conhece os nomes do Windows que o Snout sabe ler.

O ícone precisa de uma barra que mostre ícones. A do KDE e a do Ubuntu mostram; o GNOME puro só com a extensão AppIndicator. Na barra do sway o clique funciona, mas o menu do botão direito não aparece, porque ela não desenha o menu de nenhum programa.

Com o leitor de tela, passar o mouse sobre a janela não faz ele ler o que está embaixo, porque no Wayland um programa não sabe em que ponto da tela está. Pelo teclado, tudo é lido.

Fora da janela, valem os [do Windows](limites.md) e mais estes:

- Precisa do Linux 5.9 ou mais novo.
- O tamanho e a quantidade de itens de uma pasta contam tudo o que há nela, também o que está numa pasta fechada para quem pergunta. São só os números, nunca os nomes.
- Uma lista que já está na tela mostra o que mostrava até se refazer, o que leva um instante depois que uma pasta se fecha.
- Um disco em exFAT não avisa o que muda. O serviço o compara de novo quando alguém busca, no máximo a cada 45 segundos, e o que muda nele não entra nas mudanças recentes. O mesmo vale para outros sistemas de arquivos que não dão avisos, e o registro do serviço diz quais são.
- Antes do Linux 5.17 o sistema avisa uma troca de nome como duas coisas soltas, e nas mudanças recentes ela aparece como um apagado e um criado.
- Num disco que não guarda a data de criação, o que mudou é esquecido quando o serviço desliga.
- Um arquivo com dois nomes (hard link) aparece uma vez para cada um. Quando ele muda por um dos nomes, o outro continua com o tamanho e a data de antes até alguém mexer nele ou o serviço ligar de novo.
- O tamanho de um arquivo que um programa mantém aberto, como um log, só se acerta quando ele é fechado. Receber um aviso por gravação resolveria, mas medi e cada gravação de qualquer programa do computador passaria de 0,6 para 1,3 microssegundo.
- Muita coisa criada de uma vez demora a aparecer: com 941 mil arquivos criados em 67 segundos, o serviço levou mais meio minuto para alcançar.

## Para desenvolver

As bibliotecas de que a janela precisa são as da lista em [Instalar](#instalar). O serviço precisa de administrador, e o resto não:

```bash
cargo build --release
sudo target/release/snout-service serve /var/lib/snout
target/release/snout-cli foto
target/release/snout
```

`assets/linux/snout.service` é o arquivo com que o systemd liga o serviço junto com o computador. Ele espera o programa em `/usr/lib/snout`.

```bash
cargo test
```

O principal continua sendo a simulação: um disco falso muda no meio da leitura e das comparações, e no fim o índice tem de ser igual a ele. `SEEDS=1-5000 cargo test --release linux::` faz uma varredura longa. O `snout-cli` é testado de fora, sobre arquivos de verdade. Os testes com os avisos do sistema e com várias contas precisam de administrador, e por isso rodam à parte, um de cada vez:

```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=sudo cargo test --test linux -- --ignored
```

A janela é testada inteira sem tela nenhuma: os testes mandam teclas e cliques e olham o que ela fez, em `src/bin/snout/linux/window/tests.rs`. Para ver de verdade sem abrir nada na frente de quem está trabalhando, `examples/measure-window.sh` abre uma tela que só existe na memória, usa o Snout com um mouse e um teclado de mentira, tira fotos e mede:

```bash
cargo build --release --bin snout --example mouse
bash examples/measure-window.sh target/release /tmp/fotos
```

Com telas dessas, a janela foi conferida nos gerenciadores do GNOME (Mutter) e do KDE (KWin), no sway, no Weston e no X11 com o Openbox: abrir, buscar, menus e submenus, copiar e colar com outros programas, mover, puxar as bordas, maximizar, esconder, tela cheia, colunas, tema claro e escuro e tela a 150%. Falta um computador só com Linux, com monitor e mouse de verdade.

A tecla foi conferida no GNOME Shell 50, no KWin 6.6 com o portal do KDE, no sway e no X11: escolher, trocar, desistir, ficar sem nenhuma, abrir com tudo fechado e trazer a janela de trás de outra. O ícone foi conferido na barra do GNOME, com a extensão do Ubuntu, e na do sway. Faltou vê-lo na barra do KDE, que não rodou aqui.

O pacote é gerado e aberto por um teste, que confere cada arquivo, a permissão e o dono, e instala, atualiza e remove o `.tar.gz` numa pasta à parte. À mão, um `.deb` gerado no Ubuntu 22.04 foi instalado nele e no 26.04, com o `apt`. No 26.04 foi também atualizado com a janela e o ícone abertos, atualizado com o serviço desligado de propósito, que continuou desligado, removido com o ícone no ar e limpo sem deixar arquivo. O 22.04 era só uma pasta com o sistema dentro, então lá a janela abriu e buscou, mas o serviço não foi ligado. O `.tar.gz` não foi experimentado fora do Ubuntu.

O que cada conta vê foi conferido com o serviço ligado pelo systemd. Num computador com 136 mil itens, o administrador, uma pessoa e uma conta sem nada pediram a lista inteira, e ela foi igual, item por item, à do `find` feito por cada um.

As funções com os arquivos foram conferidas em telas dessas. No sway, um arquivo e depois três foram arrastados para janelas feitas em GTK, que receberam os caminhos certos. No X11 foi um. A pergunta da pasta foi conferida com a janela do KDE, para copiar e para deixar uma pasta de fora. Faltaram a do GNOME e arrastar para dentro do gerenciador de arquivos de cada ambiente.

As abas, o painel de pastas, as Opções, os favoritos, as colunas, a tela dos discos, as listas guardadas e a busca pelo navegador foram conferidos no sway, e guardar a janela no ícone, nele e no X11. Um disco de verdade saiu do índice e voltou com o serviço ligado. Três coisas ficaram sem ver. O Ubuntu dos testes não tem a tela que pede a senha de administrador, então o pedido foi conferido com um programa de mentira no lugar do `pkexec`. A página não foi aberta de outro aparelho nem num navegador do próprio Linux. E ela não começou junto com uma sessão de verdade, só com o arquivo que manda começar no lugar certo.

A Lixeira foi conferida com o `gio`, a ferramenta do GNOME, que listou e devolveu o que o Snout excluiu, e com três discos à parte: um em ext4, um em FAT32 e um em que a conta não podia criar a Lixeira.

As miniaturas foram conferidas com JPEG, PNG, WebP, GIF, SVG, PDF e um vídeo WebM, e com uma foto estragada, que fica com o símbolo. O nome que o Snout dá a cada uma foi comparado com o que o GLib, do GNOME, daria. Um teste roda um programa dentro da caixa e confere que ele não vê a pasta da pessoa nem a rede.

A leitura das propriedades foi conferida com amostras de cada formato da tabela feitas por outros programas, e a do PDF, dentro da caixa. O que mudou por último é testado com histórias sorteadas, em que o serviço cai e volta no meio, e com o serviço de verdade. Na tela virtual foram vistos o campo, a lista com as mil mudanças, uma pasta fechada para a conta e a lista voltando depois de religar o serviço. Faltou ver um gerenciador de arquivos mostrar o item a partir dela, porque aquela tela não tinha nenhum, e um sistema anterior ao Linux 5.17.

O leitor de tela foi conferido com o Orca 50, lendo no registro dele o que cada tecla fez ele falar, e com a biblioteca que os programas de acessibilidade usam. Ninguém que dependa de um leitor usou o Snout ainda.

Foram conferidos à mão os discos em ext4, btrfs (com um subvolume), xfs, FAT32 e exFAT, ligados e ejetados com o serviço no ar, e o serviço ligado pelo systemd. Os discos eram arquivos montados como disco. Faltou testar o serviço num computador só com Linux, com um pendrive de verdade, em outra distribuição e com um núcleo mais antigo que o 6.18.
