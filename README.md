# achei

Busca instantânea de arquivos no Windows, escrita do zero em Rust. A ideia é ter o que o Everything faz de melhor, que é achar qualquer arquivo enquanto se digita, gastando o mínimo de memória possível e com a minha cara.

Por enquanto existe só o motor, usado pela linha de comando. O serviço do Windows, a janela e o instalador vêm depois.

## Como funciona

O NTFS guarda uma entrada por arquivo numa tabela única, a MFT. Ler essa tabela direto do volume é muito mais rápido do que abrir pasta por pasta, e é isso que permite indexar um disco inteiro em cerca de um segundo. Depois da primeira leitura, o motor acompanha o USN Journal, o diário em que o Windows anota cada mudança, e nunca mais precisa ler tudo.

O índice foi desenhado em volta da memória:

- Cada nome é guardado uma vez só, em ordem alfabética e sem repetir o começo que ele tem em comum com o anterior. Neste computador há menos nomes diferentes do que metade dos itens, então isso também deixa a busca mais curta.
- Os itens ficam na ordem dos nomes. A posição de um item já é a ordem alfabética dele, sem lista à parte.
- Pasta, tamanho e data usam só os bits necessários. Os poucos valores grandes demais vão para uma lista separada em vez de alargar a coluna toda.
- O arquivo de índice é mapeado, não carregado. Se outro programa precisar de memória, o Windows descarta essas páginas e lê de novo quando fizer falta.

O arquivo de índice não é alterado. O que muda depois fica numa lista pequena em memória, e de tempos em tempos tudo é gravado num índice novo.

Uma linha do diário nunca é aplicada pelo que ela diz: o motor pergunta ao NTFS como o arquivo está naquele momento. Fica mais simples do que simular cada renomeação, e reler uma linha não causa problema.

## Resultado

Medido em 28/12/2026, com C: e D: em NTFS, contra o Everything 1.5.0.1427b aberto na mesma máquina (Ryzen 7 9800X3D, 32 GB).

| | achei | Everything |
|---|---|---|
| Itens | 709.942 | 712.949 |
| Memória privada | 1,2 a 1,7 MB | 86,4 MB |
| Conjunto de trabalho | 15 a 20 MB | 120,5 MB |
| Busca por nome | 2,1 a 2,6 ms | 1,4 a 2,4 ms |
| Busca por caminho | 5,6 a 6,0 ms | 1,0 a 2,4 ms |
| Ordenar todos os itens | 52 a 64 ms | listas prontas |

O índice ocupa 15,5 MB e a leitura completa dos dois discos levou de 0,9 a 1,4 s. A comparação de memória não é inteiramente justa: o Everything já inclui a janela, e o achei ainda não tem uma.

Os 3.007 itens a mais do Everything não existem mais no disco. Na amostra que olhei, quase todos eram temporários de compilação do Rust já apagados. Fora eles, as duas listas são iguais. Nas datas de pasta em que os dois discordavam, o Windows confirmou o achei em 118 de 120.

Durante a leitura completa ou a gravação de um índice novo, a memória sobe para 75 a 90 MB por cerca de um segundo e volta.

## Limites conhecidos

- Só NTFS. Volumes exFAT, FAT e ReFS ficam de fora.
- Ler o volume exige administrador. Isso some para quem usa quando o serviço existir.
- O tamanho de um arquivo que está aberto e crescendo, como um log, só é atualizado quando o programa o fecha, porque é aí que o diário avisa.
- A busca aceita termos separados por espaço, aspas e caminhos com `\`. Ainda não há curingas, `|`, `!` nem filtros como `ext:`.

## Como rodar

Precisa do Rust estável com as ferramentas de compilação da Microsoft. Num terminal de administrador:

```powershell
cargo run --release -- indexar C:\indice.achei C D
cargo run --release -- acompanhar C:\indice.achei
```

O `acompanhar` responde a cada linha digitada e aceita `:ordem nome|caminho|tamanho|data`, `:memoria`, `:fundir` e `:sair`. Para uma busca só, sem seguir mudanças, `cargo run --release -- buscar C:\indice.achei relatorio` funciona sem administrador.

## Testes

```powershell
cargo test
```

O principal é uma simulação: um disco falso muda ao acaso (cria, move, faz hard link, apaga com o arquivo em uso, reaproveita registros) e o motor acompanha pelo diário, sempre atrasado como na vida real. No fim, a lista, os tamanhos, as datas, as buscas e as quatro ordens têm de bater com uma conferência direta. `ACHEI_SEMENTES=1000` com `cargo test --release` faz uma varredura longa.

O acesso ao volume precisa de administrador e de um disco de verdade, então fica fora da suíte. Quem cobre essa parte é o comparador, com o Everything aberto:

```powershell
cargo run --release --example comparar -- tudo C:\indice.achei
```

Ele confere item por item, cria e apaga arquivos numa pasta de teste ao lado do índice e compara o índice acompanhado com uma leitura nova do disco. Quando os dois programas discordam, quem decide é o próprio Windows.
