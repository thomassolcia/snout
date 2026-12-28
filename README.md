<img src="assets/snout.png" width="128" alt="A logo do Snout, um focinho de gato laranja">

# Snout

Busca instantânea de arquivos no Windows, escrita do zero em Rust. A ideia é ter o que o Everything faz de melhor, que é achar qualquer arquivo enquanto se digita, gastando o mínimo de memória possível e com a minha cara.

![A janela do Snout procurando por "relatorio" numa pasta de demonstração](docs/janela.png)

O nome é focinho em inglês: ele fareja o arquivo e aponta onde está.

## Como funciona

São dois programas. O `snout-service.exe` roda como serviço, mantém o índice dos discos em dia e responde às buscas. O `snout.exe` é a janela: não lê disco nenhum e não precisa de administrador. Ela abre já com a lista em cerca de 45 ms, ou de 110 a 200 ms na primeira vez, então não fica escondida na bandeja. Fechar encerra o processo.

### O índice

O NTFS guarda uma entrada por arquivo numa tabela única, a MFT. Ler essa tabela direto do volume é muito mais rápido do que abrir pasta por pasta, e é isso que permite indexar um disco inteiro em cerca de um segundo. Depois da primeira leitura, o motor acompanha o USN Journal, o diário em que o Windows anota cada mudança, e só lê tudo de novo se o diário tiver descartado alguma coisa.

O índice foi desenhado em volta da memória:

- Cada nome é guardado uma vez só, em ordem alfabética e sem repetir o começo que ele tem em comum com o anterior. Neste computador há menos nomes diferentes do que metade dos itens, então isso também deixa a busca mais curta.
- Os itens ficam na ordem dos nomes. A posição de um item já é a ordem alfabética dele, sem lista à parte.
- Pasta, tamanho e data usam só os bits necessários. Os poucos valores grandes demais vão para uma lista separada em vez de alargar a coluna toda.
- O arquivo de índice é mapeado, não carregado. Se outro programa precisar de memória, o Windows descarta essas páginas e lê de novo quando fizer falta.

O arquivo de índice não é alterado. O que muda depois fica numa lista pequena em memória, e de tempos em tempos tudo é gravado num índice novo.

Uma linha do diário nunca é aplicada pelo que ela diz: o motor pergunta ao NTFS como o arquivo está naquele momento. Fica mais simples do que simular cada renomeação, e reler uma linha não causa problema.

### O serviço e a janela

Os dois conversam por um pipe com nome. Quem guarda o resultado da busca é o serviço, e a janela pede só o pedaço da lista que está na tela. Por isso ela gasta a mesma coisa com dez ou com setecentos mil achados.

Ler um volume direto exige privilégio, e o serviço roda como SYSTEM. Isso pesou em algumas decisões:

- O executável fica em Arquivos de Programas e o índice numa pasta ao lado, fechada para usuários comuns.
- O serviço abre mão dos privilégios que não usa.
- Qualquer usuário do computador pode perguntar, mas só o sistema e administradores podem abrir a outra ponta do canal. Assim um programa comum não se passa pelo serviço. O canal não aceita conexão de outra máquina.
- Cada volume é aberto só na hora da consulta. Com ele aberto o tempo todo, o Windows não deixaria remover um HD externo com segurança.

A janela usa os controles do próprio Windows, sem navegador embutido nem biblioteca de interface.

### O visual

As cores são grafite e âmbar, e o trecho buscado aparece grifado no nome e na pasta, como se tivesse passado um marca-texto. O tema acompanha o do Windows, e no alto contraste valem as cores que a pessoa escolheu lá. Os textos ficam em português quando o Windows está em português e em inglês nos demais.

![A mesma busca com o Windows no tema claro](docs/janela-clara.png)

A lista continua sendo o controle do Windows, que cuida do teclado, da rolagem e dos leitores de tela. Só o desenho das linhas é nosso, porque o dele não tem tema escuro nem sabe grifar um pedaço do texto.

A logo é um focinho de gato montado no PhotoCraft por um script, o `assets/logo.ps1`, com formas vetoriais em camadas. Mudar uma cor é mudar uma linha e rodar de novo, e ele refaz também o arquivo em camadas para abrir no editor. Os ícones de 16 a 24 pixels têm um desenho próprio, sem bigodes nem listras, que nesse tamanho virariam sujeira.

## Resultado

Medido em 28/12/2026, com C: e D: em NTFS e cerca de 720 mil itens, ao lado do Everything 1.5.0.1427b (Ryzen 7 9800X3D, 32 GB). Nos dois casos a conta junta serviço e janela.

| Memória | Snout | Everything |
|---|---|---|
| Privada, com a janela aberta | 7,3 MB | 90,4 MB |
| Privada, com a janela fechada | 2,4 MB | não medi |
| Conjunto de trabalho, com a janela aberta | 44,5 MB | 132,2 MB |

Do texto digitado até a lista mudar na tela foram de 4 a 8 ms, e 28 ms na primeira busca depois de montar o índice. Uma mudança no disco aparece sozinha em até um segundo. Parado, o Snout não gasta processador que dê para medir. A janela tem 455 KB, o serviço 0,9 MB e o índice 15,9 MB. O instalador, com os dois dentro, tem 1,8 MB.

O motor sozinho, comparado item por item com o Everything numa medição anterior do mesmo dia:

| | Snout | Everything |
|---|---|---|
| Itens | 709.942 | 712.949 |
| Busca por nome | 2,1 a 2,6 ms | 1,4 a 2,4 ms |
| Busca por caminho | 5,6 a 6,0 ms | 1,0 a 2,4 ms |
| Ordenar todos os itens | 52 a 64 ms | listas prontas |

Os 3.007 itens a mais do Everything não existem mais no disco. Na amostra que olhei, quase todos eram temporários de compilação do Rust já apagados. Fora eles, as duas listas são iguais. Nas datas de pasta em que os dois discordavam, o Windows confirmou o Snout em 118 de 120.

Durante a leitura completa ou a gravação de um índice novo, a memória do serviço sobe para 75 a 90 MB por cerca de um segundo e volta.

## Limites conhecidos

- Só discos fixos em NTFS. exFAT, FAT, ReFS, pendrives e rede ficam de fora.
- Qualquer usuário do computador vê, pela busca, os nomes dos arquivos dos outros usuários. O conteúdo continua protegido pelo Windows.
- O tamanho de um arquivo que está aberto e crescendo, como um log, só é atualizado quando o programa o fecha, porque é aí que o diário avisa.
- A busca aceita termos separados por espaço, aspas e caminhos com `\`. Ainda não há curingas, `|`, `!` nem filtros como `ext:`.
- A janela escolhe um item por vez e ainda não lembra tamanho, posição nem largura das colunas.
- O instalador não tem assinatura digital. Quem baixar pela internet vai ver o aviso do SmartScreen.
- Num volume sem diário, o serviço liga um de até 32 MB. Esse caso não foi testado, porque os dois discos daqui já tinham.

## Como instalar

Precisa do Rust estável com as ferramentas de compilação da Microsoft. Para gerar o instalador:

```powershell
powershell -ExecutionPolicy Bypass -File empacotar.ps1
```

O `snout-setup.exe` que sai daí é um arquivo só. Ele copia os programas para `C:\Program Files\Snout`, registra e liga o serviço, cria o atalho no menu Iniciar e entra na lista de aplicativos do Windows, por onde também se remove. Abrir de novo com uma versão mais nova atualiza e aproveita o índice.

![A primeira página do instalador](docs/instalador.png)

A janela do instalador roda como a pessoa que a abriu, e só a cópia pede administrador. Assim o Snout que abre no fim não herda o privilégio. Para instalar sem janela, `snout-setup.exe --apply` num terminal de administrador.

Remover apaga o programa, o serviço e o índice. O Windows não deixa apagar um programa enquanto ele roda, então o próprio desinstalador vai para a pasta temporária do sistema e some quando o computador reiniciar. O registro do serviço fica em `data\service.log`, na pasta da instalação.

## Como usar

| Tecla | O que faz |
|---|---|
| Setas, Page Up e Page Down | anda na lista sem sair do campo de busca |
| Enter ou duplo clique | abre |
| Ctrl+Enter | mostra na pasta |
| Ctrl+C | copia o arquivo e o caminho: o Explorer cola um, um editor de texto cola o outro |
| Ctrl+Shift+C | copia só o caminho |
| Esc | limpa a busca e, com ela vazia, fecha |

## Para desenvolver

O exemplo `pasta` faz o papel do serviço com uma pasta comum, sem administrador. Com o Snout instalado, pare antes o serviço `snout`, porque os dois usam o mesmo canal:

```powershell
cargo run --example pasta -- C:\alguma\pasta
cargo run
```

Na versão de desenvolvimento, `SNOUT_TEMA=claro` ou `escuro` e `SNOUT_IDIOMA=ingles` mostram o outro tema e o outro idioma sem mexer no Windows.

O motor também funciona pela linha de comando, com `index`, `search` e `watch`. `cargo run --release --bin snout-service` mostra como usar cada um.

## Testes

```powershell
cargo test
```

O principal é uma simulação: um disco falso muda ao acaso (cria, move, faz hard link, apaga com o arquivo em uso, reaproveita registros) e o motor acompanha pelo diário, sempre atrasado como na vida real. No fim, a lista, os tamanhos, as datas, as buscas e as quatro ordens têm de bater com uma conferência direta. `SNOUT_SEMENTES=1000` com `cargo test --release` faz uma varredura longa.

O mesmo disco falso testa o serviço, com a conversa passando por um pipe de verdade: várias janelas ao mesmo tempo, disco com defeito, diário perdido, índice estragado e o serviço caindo e voltando com a janela aberta.

Os programas compilados também são conferidos, porque o ícone e a ficha de versão são montados byte a byte no `build.rs` e um erro ali não quebra a compilação.

Ficam fora da suíte o acesso ao volume e o registro do serviço, que precisam de administrador, e o desenho das janelas. A instalação foi conferida à mão em 28/12/2026, pela janela e em silêncio: instalar, atualizar com o serviço no ar, remover com a busca aberta sem deixar pasta, atalho nem registro, e derrubar o serviço para ver o Windows religá-lo em 5 segundos. Não foi testado responder "Não" ao pedido de administrador, que o Windows daqui está configurado para não fazer, nem o alto contraste ou um monitor com outra escala. O acesso ao volume é conferido por um comparador, com o Everything aberto. Num terminal de administrador:

```powershell
cargo run --release --bin snout-service -- index C:\index.snout C D
cargo run --release --example comparar -- tudo C:\index.snout
```

Ele confere item por item, cria e apaga arquivos numa pasta de teste ao lado do índice e compara o índice acompanhado com uma leitura nova do disco. Quando os dois programas discordam, quem decide é o próprio Windows.
