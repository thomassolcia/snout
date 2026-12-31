# Desempenho

Medido em dezembro de 2026 num Ryzen 7 9800X3D com 32 GB, no Windows 11, contra o Everything 1.5.0.1427b. A memória é a privada, somando o serviço e a janela.

## Memória

| | Snout | Everything |
|---|---|---|
| Janela aberta | 6,3 a 8,1 MB | 90,4 a 168,6 MB |
| Miniaturas cheias de imagens | 10,7 MB | não medido |
| Janela fechada | 1,7 a 3,3 MB | não medido |

O Snout tinha de 750 mil a 817 mil itens. O Everything tinha 725 mil no primeiro número e 933 mil no segundo, um dia depois. Ao ler os discos do zero, o Snout usa até 152 MB por cerca de um segundo.

## Velocidade

| | Snout | Everything |
|---|---|---|
| Busca por nome | 2,5 a 2,8 ms | 1,7 a 3,1 ms |
| Expressão regular | 7,1 a 8,0 ms | 13 a 42 ms |
| Busca por caminho | 4,4 a 7,4 ms | 2,7 a 20,8 ms |
| Busca por tamanho ou data | 3 a 5,6 ms | 0,4 a 2,6 ms |
| Da tecla à lista na tela | 4 a 15 ms | 2 a 3 ms |
| Arquivo novo na tela | 6 ms | 5 ms |

Nome e expressão regular foram medidos com 817 mil itens no Snout e 933 mil no Everything. Caminho, digitação e arquivo novo, com 1,2 milhão nos dois.

## Linux

No Ubuntu 26.04 dentro do WSL 2, com 1 milhão de itens:

| | Snout |
|---|---|
| Serviço, parado | 1,5 a 1,7 MB |
| Janela | 1,0 MB só dela, 7,5 MB com as partes que o sistema divide |
| Busca, dentro do serviço | 3 a 6 ms |
| Arquivo novo na lista | 2 ms |
