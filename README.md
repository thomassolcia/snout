# achei

Busca instantânea de arquivos no Windows, escrita do zero em Rust. A ideia é ter o que o Everything faz de melhor, que é achar qualquer arquivo enquanto se digita, gastando o mínimo de memória possível e com a minha cara.

![A janela do achei procurando por "relatorio" numa pasta de demonstração](docs/janela.png)

Já existem o motor, o serviço do Windows e a janela. Faltam a personalização visual e o instalador.

## Como funciona

São dois programas. O `achei-servico.exe` roda como serviço, mantém o índice dos discos em dia e responde às buscas. O `achei.exe` é a janela: não lê disco nenhum e não precisa de administrador. Ela abre já com a lista em cerca de 45 ms, ou de 110 a 200 ms na primeira vez, então não fica escondida na bandeja. Fechar encerra o processo.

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

## Resultado

Medido em 28/12/2026, com C: e D: em NTFS e cerca de 720 mil itens, ao lado do Everything 1.5.0.1427b (Ryzen 7 9800X3D, 32 GB). Nos dois casos a conta junta serviço e janela.

| Memória | achei | Everything |
|---|---|---|
| Privada, com a janela aberta | 8,1 MB | 90,4 MB |
| Privada, com a janela fechada | 3,0 MB | não medi |
| Conjunto de trabalho, com a janela aberta | 49,5 MB | 132,2 MB |

Do texto digitado até a lista mudar na tela foram de 4 a 8 ms, e 28 ms na primeira busca depois de montar o índice. Uma mudança no disco aparece sozinha em até um segundo. Parado, o achei não gasta processador que dê para medir. A janela tem 201 KB, o serviço 0,7 MB e o índice 15,8 MB.

O motor sozinho, comparado item por item com o Everything numa medição anterior do mesmo dia:

| | achei | Everything |
|---|---|---|
| Itens | 709.942 | 712.949 |
| Busca por nome | 2,1 a 2,6 ms | 1,4 a 2,4 ms |
| Busca por caminho | 5,6 a 6,0 ms | 1,0 a 2,4 ms |
| Ordenar todos os itens | 52 a 64 ms | listas prontas |

Os 3.007 itens a mais do Everything não existem mais no disco. Na amostra que olhei, quase todos eram temporários de compilação do Rust já apagados. Fora eles, as duas listas são iguais. Nas datas de pasta em que os dois discordavam, o Windows confirmou o achei em 118 de 120.

Durante a leitura completa ou a gravação de um índice novo, a memória do serviço sobe para 75 a 90 MB por cerca de um segundo e volta.

## Limites conhecidos

- Só discos fixos em NTFS. exFAT, FAT, ReFS, pendrives e rede ficam de fora.
- Qualquer usuário do computador vê, pela busca, os nomes dos arquivos dos outros usuários. O conteúdo continua protegido pelo Windows.
- O tamanho de um arquivo que está aberto e crescendo, como um log, só é atualizado quando o programa o fecha, porque é aí que o diário avisa.
- A busca aceita termos separados por espaço, aspas e caminhos com `\`. Ainda não há curingas, `|`, `!` nem filtros como `ext:`.
- A janela escolhe um item por vez e ainda não lembra tamanho, posição nem largura das colunas.
- Num volume sem diário, o serviço liga um de até 32 MB. Esse caso não foi testado, porque os dois discos daqui já tinham.

## Como rodar

Precisa do Rust estável com as ferramentas de compilação da Microsoft. Para instalar, num terminal de administrador:

```powershell
cargo build --release
cargo run --release --bin achei-servico -- instalar
```

Isso copia os dois programas para `C:\Program Files\achei`, registra o serviço e o liga. Rodar de novo atualiza, e o mesmo comando com `remover` desfaz tudo. O registro do serviço fica em `dados\servico.log`, na mesma pasta.

| Tecla | O que faz |
|---|---|
| Setas, Page Up e Page Down | anda na lista sem sair do campo de busca |
| Enter ou duplo clique | abre |
| Ctrl+Enter | mostra na pasta |
| Ctrl+C | copia o arquivo e o caminho: o Explorer cola um, um editor de texto cola o outro |
| Ctrl+Shift+C | copia só o caminho |
| Esc | limpa a busca e, com ela vazia, fecha |

Para mexer na janela sem administrador, o exemplo `pasta` faz o papel do serviço com uma pasta comum:

```powershell
cargo run --example pasta -- C:\alguma\pasta
cargo run
```

O motor também funciona pela linha de comando, com `indexar`, `buscar` e `acompanhar`. `cargo run --release --bin achei-servico` mostra como usar cada um.

## Testes

```powershell
cargo test
```

O principal é uma simulação: um disco falso muda ao acaso (cria, move, faz hard link, apaga com o arquivo em uso, reaproveita registros) e o motor acompanha pelo diário, sempre atrasado como na vida real. No fim, a lista, os tamanhos, as datas, as buscas e as quatro ordens têm de bater com uma conferência direta. `ACHEI_SEMENTES=1000` com `cargo test --release` faz uma varredura longa.

O mesmo disco falso testa o serviço, com a conversa passando por um pipe de verdade: várias janelas ao mesmo tempo, disco com defeito, diário perdido, índice estragado e o serviço caindo e voltando com a janela aberta.

Ficam fora da suíte o acesso ao volume e o registro do serviço, que precisam de administrador, e o desenho da janela. A instalação foi conferida à mão em 28/12/2026: instalar, remover sem deixar sobras, derrubar o serviço e ver o Windows religá-lo em 5 segundos, e atualizar com a janela aberta. O acesso ao volume é conferido por um comparador, com o Everything aberto. Num terminal de administrador:

```powershell
cargo run --release --bin achei-servico -- indexar C:\indice.achei C D
cargo run --release --example comparar -- tudo C:\indice.achei
```

Ele confere item por item, cria e apaga arquivos numa pasta de teste ao lado do índice e compara o índice acompanhado com uma leitura nova do disco. Quando os dois programas discordam, quem decide é o próprio Windows.
