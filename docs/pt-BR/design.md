# Regras do visual

Estas regras mantêm as telas parecidas. Os números estão em [`src/design.rs`](../../src/design.rs) e as cores em [`src/theme.rs`](../../src/theme.rs). Um teste recusa medida ou cor escrita em outro lugar.

## Cor

O âmbar mostra onde a pessoa está e o que ela escolheu: o campo ativo, a linha selecionada, a estrela de um favorito, o botão principal. O texto encontrado leva um tom mais fraco, e nada mais usa essa cor.

| Nome | Escuro | Claro | Para quê |
|---|---|---|---|
| `back` | `#1B1A18` | `#FBF9F5` | janela |
| `field` | `#282622` | `#FFFFFF` | campos de texto |
| `text` | `#ECE9E3` | `#26231E` | texto principal |
| `muted` | `#A59F94` | `#6B6458` | texto secundário |
| `line` | `#38352F` | `#E2DCCF` | contornos |
| `accent` | `#F2B33D` | `#B57808` | foco e escolha |
| `hover` | `#282622` | `#F5F0E6` | sob o mouse |
| `chosen` | `#35322C` | `#EEE5D3` | selecionado |

- O texto tem contraste de pelo menos 4,5 com o fundo.
- No alto contraste, as cores são as escolhidas no sistema.

## Espaço

- Os espaços andam de quatro em quatro: 4, 8, 12, 16 e 24.
- As linhas têm 28 de altura, os botões 34 e o campo de busca 38.
- Os cantos são de 6, ou de 4 num botão dentro de outra parte.
- Toda tela cabe num monitor de 1080 linhas a 150%.

## Telas

- Um botão principal por tela, em âmbar.
- As mudanças valem na hora. Não há botão de salvar.
- Tudo funciona pelo teclado e com leitor de tela.

## Menus

- Num menu, ou toda linha tem ícone ou nenhuma tem.
- Duas linhas nunca têm o mesmo ícone.
- O certo quer dizer ligado ou desligado. O ponto, uma escolha entre várias.
