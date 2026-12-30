# A janela do Snout no Linux: dois protótipos

A mesma janela feita de dois jeitos, para escolher com números. Os dois têm o campo de busca, os filtros, a lista com colunas que ordenam, o grifo do que foi achado e a barra de rolagem, e fazem a busca de verdade no serviço. O que é igual está em `src/lib.rs`.

- **`proprio`** pinta cada ponto e fala direto com o Wayland, o sistema de janelas dos Linux atuais. É o que o Snout faz no Windows.
- **`gtk`** usa as peças prontas do GTK 4, a biblioteca de janelas do GNOME.

| Desenho próprio | GTK 4 |
|---|---|
| ![A janela com desenho próprio](proprio.png) | ![A janela com GTK](gtk.png) |

## Medidas

Em 30/12/2026, no Ubuntu 26.04 dentro do Windows (WSL 2), com 1.078.767 itens no índice e a janela em 1100 × 660. `medir.sh` abre, usa e mede os dois do mesmo jeito. Os números são os das duas últimas rodadas, que quase não variaram.

| | Próprio | GTK 4 | GTK 4, janela vazia |
|---|---|---|---|
| Memória só dele, ao abrir | 0,9 MB | 20 MB | 7,3 MB |
| Memória só dele, depois de usar | 1,0 MB | 29 MB | |
| Total, com o desenho da janela e a parte dele nas bibliotecas | 7 MB | 43 a 52 MB | 29 MB |
| Do comando até a janela aparecer cheia | 12 ms | 88 ms | 40 ms |
| Da tecla até o resultado desenhado | 9 ms | 25 a 28 ms | |
| Processador para rolar, buscar, filtrar e ordenar | 120 ms | 1.170 ms | |
| Tamanho do programa | 0,9 MB | 0,8 MB, mais o GTK | |

A janela vazia mostra o mínimo que o GTK gasta. Uma lista feita à mão dentro dele deve ficar entre os 7 e os 20 MB, porque a pronta mantém umas duzentas linhas montadas para mostrar dezessete.

O GTK foi medido desenhando pelo processador, que é o caminho dele que gasta menos memória. O normal é usar a placa de vídeo, e isso não deu para medir aqui: na tela virtual ele não abriu com ela.

Paradas, as duas gastam 0,1 ms de processador por segundo. Quando um arquivo muda no disco com a janela aberta, a lista se atualiza: isso custa de 1 a 2 ms no desenho próprio e uns 10 ms no GTK, ou 110 com o mouse em cima da lista. O número de "parada" do `medir.sh` não é zero por isso, já que a própria medição grava arquivos.

## O que cada um cobra

O GTK já traz o leitor de tela, copiar e colar, os menus, a escrita em chinês e japonês e o X11, o sistema de janelas antigo que ainda há em muitos computadores. No desenho próprio, tudo isso teria de ser feito. Ele também abre sem sombra nem cantos arredondados no GNOME, não mostra emoji e não tem as regras para misturar, na mesma linha, um texto que se lê da direita para a esquerda com outro que não. O protótipo próprio tem 2.450 linhas contando os testes, e o do GTK, 700.

Em troca, o desenho próprio fica igual ao do Windows, enquanto o GTK impõe parte do visual dele, como o título no meio e a sombra.

A memória do protótipo próprio vai crescer com o que falta. Para comparar, no Windows o Snout inteiro abre com 4,4 MB.

## O que foi conferido

Nos dois: escrever, filtrar, ordenar, rolar com a roda e arrastando a barra, e andar na lista com as setas. No próprio, também: acentos com tecla morta, nomes em russo, grego, árabe e vietnamita, tela a 150%, redimensionar pela borda, e fechar pelo X e pelo Esc. Tudo numa tela virtual do sway. O do GTK também abriu no X11.

No gerenciador de janelas do GNOME os dois abriram e mostraram a lista, mas ali não havia como clicar. Ficou sem teste: maximizar e minimizar, abrir um arquivo, o KDE e um computador só com Linux.

## Rodar

Com o serviço do Snout no ar ([como](../../docs/linux.md)):

```bash
sudo apt install libgtk-4-dev libxkbcommon-dev libfreetype-dev libfontconfig-dev libharfbuzz-dev
cargo run --release --bin proprio
cargo run --release --bin gtk
```

`cargo test` confere a conversa com o Wayland, o desenho, as letras, o campo e a rolagem. Para medir são precisos também `sway`, `wtype` e `grim`:

```bash
cargo build --release
./medir.sh target/release
```

O `rato` é um mouse de mentira para a tela virtual, e só serve para a medição.
