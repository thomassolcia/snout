# Memória e velocidade

Medido em 28 e 29/12/2026, com C: e D: em NTFS, ao lado do Everything 1.5.0.1427b (Ryzen 7 9800X3D, 32 GB). Nos dois casos a conta junta serviço e janela. Os números do Snout são de 750 a 817 mil itens. Os do Everything são de duas horas diferentes: 90,4 MB pouco depois de instalado, com 725 mil itens, e 168,6 MB um dia depois, sem reiniciar, com 933 mil na lista dele.

| Memória | Snout | Everything |
|---|---|---|
| Privada, com a janela aberta | 6,3 a 8,1 MB | 90,4 a 168,6 MB |
| Privada, com a grade cheia de imagens | 10,7 MB | não medi |
| Privada, com a janela fechada | 1,7 a 3,3 MB | não medi |
| Privada, a mais com uma combinação de teclas | 1,3 a 1,5 MB | não medi |
| Privada, a mais com o ícone perto do relógio | 1,8 MB | não medi |
| Conjunto de trabalho, com a janela aberta | 36 a 57 MB | 132,2 a 215,8 MB |

O conjunto de trabalho varia porque inclui as páginas do índice que o Windows deixou na memória, e ele as retira quando precisa.

A grade custa um pouco mais. Num monitor de 1920x1080, com a janela maximizada e rolando milhares de imagens, ela foi de 4,5 para 13,6 MB no pior momento. De volta à lista, de 1 a 5 MB continuam lá até fechar: são as partes do Windows que leem fotos, vídeos e PDFs.

Outras duas situações gastam mais. Ordenar tudo por qualquer coisa que não seja o nome precisa de uma lista à parte, de uns 3 MB, que some ao voltar para o nome ou fechar a janela. Com tudo selecionado nessa ordem e o disco mudando, o total chegou a 10,7 MB. E abrir "Mais opções do Windows" soma uns 5 MB à janela, ou 8 com 900 arquivos selecionados. Uma parte disso, até 3 MB, continua lá até ela fechar. O histórico e os favoritos quase não pesam, porque são lidos do registro na hora: abrir mais de mil vezes o menu de um ou do outro, cheio, somou no máximo 0,2 MB à janela.

Do texto digitado até a lista mudar na tela foram de 6 a 18 ms com essa quantidade de itens, e há uma medida mais nova abaixo. Inverter a seleção na lista inteira e ver a soma no rodapé levou de 2 a 20 ms. Dentro do serviço, buscar por tamanho ou data leva cerca de 3 ms (5,6 com 1,2 milhão de itens), com curingas de 2 a 10 ms, filtrar por tipo 5 ms, ordenar tudo por tipo ou extensão 17 ms, por atributos 41 ms, e por pasta, tamanho ou data de 59 a 71 ms. Uma mudança num disco externo aparece sozinha em cerca de um segundo, e num disco de dentro do computador bem antes, como mostra a medida abaixo. Parado, o Snout quase não gasta processador. A janela tem 1,9 MB, o serviço 1,4, o `snout-cli` 1,5 e o índice cerca de 25, dos quais 7 são das datas de criação e de acesso, dos atributos e da última mudança. Ele é um arquivo mapeado, então o que não está sendo lido não precisa ficar na memória, e a privada do serviço não mudou. O instalador, com os três programas dentro, tem 5,1 MB.

O motor sozinho, comparado com o Everything em 29/12:

| | Snout | Everything |
|---|---|---|
| Itens | 817.218 | 933.197 |
| Busca por nome | 2,5 a 2,8 ms | 1,7 a 3,1 ms |
| Expressão regular | 7,1 a 8,0 ms | 13 a 42 ms |
| Ordenar todos os itens | 61 a 75 ms | listas prontas |

Os itens a mais do Everything não existem mais no disco: em cada busca, o Windows não achou nenhum dos que só ele listava. São pastas de compilação que foram apagadas inteiras e que ele ainda mostra. Na primeira comparação, item por item e com 710 mil deles, a diferença era de 3.007, pelo mesmo motivo. Fora isso as duas listas eram iguais, e nas datas de pasta em que os dois discordavam o Windows confirmou o Snout em 118 de 120.

A busca por caminho mudou depois disso e foi medida em 30/12, com 1,2 milhão de itens nos dois programas. As quantidades encontradas bateram, fora uns poucos arquivos que mudaram durante a medida. Os tempos são medianas:

| Busca | Snout | Everything |
|---|---|---|
| `src\` | 4,4 ms | 4,0 ms |
| `c:\users\` | 4,5 ms | 2,7 ms |
| `windows\system32\` | 4,3 ms | 8,0 a 8,4 ms |
| `src\main` | 5,5 ms | 5,0 a 5,3 ms |
| `path:node` | 5,9 ms | 11,3 ms |
| `path:system32 dll` | 6,1 ms | 4,2 ms |
| `src\*.rs` | 7,4 ms | 20,8 ms |

Antes, o Snout levava de 8 a 12 ms em todas elas, porque lia os nomes duas vezes: uma para saber quais pastas serviam e outra para os itens. Agora lê uma vez só, sem gastar mais memória. O Everything sobe de pasta em pasta a partir de cada item, então vai melhor quando acha logo e pior quando precisa comparar muitos nomes. Um caminho dentro de uma escolha, como `src\|foto`, ainda é conferido item por item e leva uns 12 ms.

A digitação foi medida em 31/12, com 1,2 milhão de itens, da tecla até a lista desenhada na tela. Os tempos são as medianas de cada letra em cinco palavras, digitadas sete vezes:

| Letra | Antes | Agora |
|---|---|---|
| A primeira | 18 a 24 ms | 12 a 15 ms |
| As seguintes | 10 a 17 ms | 9 a 12 ms |
| As seguintes, com poucos milhares de itens restando | 14 ms | 4 a 6 ms |

O Everything leva de 2 a 3 ms. Antes, o serviço gastava quase tanto tempo somando o espaço ocupado pelos resultados quanto buscando, e a cada letra lia todos os nomes de novo. Agora a soma passa pelas pastas uma vez só e, quando a letra anterior deixou poucos itens, a seguinte olha só para eles.

Um arquivo criado ou apagado num disco de dentro do computador apareceu na lista, ou saiu dela, em 6 ms, contra 5 ms no Everything e 412 ms antes. É a mediana de 28 mudanças feitas em 31/12, perto de uma por segundo, e todas levaram de 6 a 9 ms. Esperar pelo disco custa 0,1 MB ao serviço. Com a janela parada e todos os itens na lista, os dois programas juntos usaram de 0,03 a 0,13 s de processador em 22 segundos, conforme o quanto o disco mudava. Criar 5 mil arquivos seguidos com uma janela aberta gastou 0,23 s do serviço. O pior caso é um programa que não para de gravar num arquivo da lista: com 20 gravações por segundo, o serviço usou 9% de um núcleo.

Nas buscas por tamanho e data o Everything é mais rápido, de 0,4 a 2,6 ms, porque mantém listas prontas nessas ordens e o Snout não. Em 14 buscas desse tipo, as quantidades diferentes vinham de arquivos que já não existiam ou de tamanhos e datas que o Everything ainda não tinha atualizado. A única exceção foi um arquivo com data de 1601, que é como o Windows mostra um arquivo sem data. O Snout deixa esses fora de qualquer busca por data.

Durante a leitura completa ou a gravação de um índice novo, que também acontece quando um disco chega ou sai, a memória do serviço sobe para 75 a 100 MB por cerca de um segundo e volta. Com 1,2 milhão de itens chegou a 152 MB.
