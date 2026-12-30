# O Snout no Linux

São três programas: o serviço, que mantém o índice em dia, a janela e o `snout-cli`, que busca pelo terminal. O pacote para instalar ainda não foi feito.

```
$ snout-cli -path /usr ext:service ssh
/usr/lib/systemd/user/ssh-agent.service
/usr/lib/systemd/user/graphical-session-pre.target.wants/ssh-agent.service
```

A linguagem de busca é [a mesma do Windows](busca.md), com `/` no lugar de `\`. `snout-cli -help` mostra as opções.

## Como funciona

O índice, a busca e a conversa com quem pergunta são o mesmo código do Windows, explicado em [Como funciona](como-funciona.md). Muda de onde os arquivos vêm.

O Linux não tem uma tabela única como a do NTFS, então o serviço abre pasta por pasta, com várias leituras ao mesmo tempo. Também não há um diário que sobreviva a desligar o computador. O sistema avisa o que muda num disco inteiro, por um recurso chamado `fanotify`, mas só enquanto alguém está ouvindo. Por isso, ao ligar, o serviço já responde com o índice antigo e enquanto isso compara tudo com o disco.

Como no Windows, um aviso só diz para onde olhar, e o que vai para o índice é o que o disco responde na hora.

Entram os discos de verdade, os pendrives e a pasta temporária. Ficam de fora o que o sistema inventa, como `/proc`, as pastas de rede, os pacotes do snap e o que já aparece em outro lugar por estar montado duas vezes. `snout-service disks` mostra os que entraram.

O serviço roda como administrador, com três privilégios: entrar em qualquer pasta, não mudar a data de acesso do que lê e receber os avisos do disco. A conversa passa por um soquete em `/run/snout`, que não existe para outra máquina. O índice só o administrador lê.

### A janela

Ela pinta cada ponto e fala direto com o sistema de janelas, como no Windows. As medidas, as cores e os textos são os mesmos, e saem dos mesmos arquivos ([design](design.md)). O que muda é quem fala com o sistema: `src/bin/snout/linux`.

O Linux tem dois sistemas de janelas, o Wayland, dos atuais, e o X11, o de antes. O Snout usa o que estiver no ar. As letras são desenhadas pelo FreeType e o HarfBuzz, que todo Linux com janelas já tem, e o desenho do teclado vem do xkbcommon. Fora isso não há biblioteca nenhuma.

Isso foi decidido com dois protótipos, um com desenho próprio e outro com o GTK 4, a biblioteca de janelas do GNOME, medidos do mesmo jeito:

| | Próprio | GTK 4 |
|---|---|---|
| Memória só dele, ao abrir | 0,9 MB | 20 MB |
| Memória só dele, depois de usar | 1,0 MB | 29 MB |
| Do comando até a janela aparecer cheia | 12 ms | 88 ms |
| Da tecla até o resultado desenhado | 9 ms | 25 a 28 ms |
| Processador para rolar, buscar, filtrar e ordenar | 120 ms | 1.170 ms |

O preço é ter de fazer aqui o que o GTK já traz: menus, copiar e colar, leitor de tela e X11.

## Medidas

Em 30/12/2026, num Ubuntu 26.04 dentro do Windows (WSL 2, num Ryzen 7 9800X3D), com 1.038.182 itens. Quase todos são arquivos vazios com os nomes, os tamanhos e as datas de um Windows em uso, para a conta ser parecida com a de [lá](medidas.md). Num computador só com Linux os tempos de disco vão ser outros.

| | |
|---|---|
| Memória privada, parado | 1,5 a 1,7 MB |
| Memória privada, logo depois de 300 mil arquivos mudarem | 31 MB, e em menos de 2 minutos 1,6 |
| Índice, que o Linux tira da memória quando precisa | 31 a 34 MB |
| Ler tudo do zero | 1,5 a 2,6 s, ou 13 s sem nada na memória |
| Comparar tudo ao ligar | cerca de 2 s |
| Busca, dentro do serviço | 3 a 6 ms |
| Busca, do comando até a resposta | 7 a 10 ms |
| A mesma busca pelo nome com o `find` | 1,6 s |
| Tamanho dos programas | 1,5 MB o serviço, 0,8 MB o `snout-cli` |

Durante a leitura completa, serviço e sistema juntos chegaram a 124 MB por alguns segundos.

Com esse mesmo disco, a lista do Snout e a do `find` foram iguais, item por item, também no tipo, no tamanho e na data. As únicas diferenças foram dois logs que o sistema mantém abertos. Elas também foram iguais depois de seis programas criarem, renomearem, moverem e apagarem arquivos ao mesmo tempo por 20 segundos, com o serviço derrubado no meio.

## Limites

Valem os [do Windows](limites.md) que não falam da janela, e mais estes:

- `conteúdo:`, as propriedades (como `largura:`), as listas do Everything e a lista de mudanças recentes ainda não existem aqui. O `snout-cli` avisa quando alguém pede.
- Precisa do Linux 5.9 ou mais novo.
- Um disco em exFAT não avisa o que muda. O serviço o compara de novo quando alguém busca, no máximo a cada 45 segundos. O mesmo vale para outros sistemas de arquivos que não dão avisos, e o registro do serviço diz quais são.
- Um arquivo com dois nomes (hard link) aparece uma vez para cada um. Quando ele muda por um dos nomes, o outro continua com o tamanho e a data de antes até alguém mexer nele ou o serviço ligar de novo.
- O tamanho de um arquivo que um programa mantém aberto, como um log, só se acerta quando ele é fechado. Receber um aviso por gravação resolveria, mas medi e cada gravação de qualquer programa do computador passaria de 0,6 para 1,3 microssegundo.
- Muita coisa criada de uma vez demora a aparecer: com 941 mil arquivos criados em 67 segundos, o serviço levou mais meio minuto para alcançar.
- Qualquer conta do computador vê, pela busca, os nomes dos arquivos das outras. O `plocate`, a busca que já vem em muitos Linux, esconde o que a pessoa não pode abrir.

## Para desenvolver

O serviço precisa de administrador, e o resto não:

```bash
cargo build --release --bin snout-service --bin snout-cli
sudo target/release/snout-service serve /var/lib/snout
target/release/snout-cli foto
```

`assets/linux/snout.service` é o arquivo com que o systemd liga o serviço junto com o computador. Ele espera o programa em `/usr/lib/snout`.

```bash
cargo test
```

O principal continua sendo a simulação: um disco falso muda no meio da leitura e das comparações, e no fim o índice tem de ser igual a ele. `SEMENTES=1-5000 cargo test --release linux::` faz uma varredura longa. O `snout-cli` é testado de fora, sobre arquivos de verdade. O teste com os avisos do sistema precisa de administrador, e por isso roda à parte:

```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=sudo cargo test --test linux -- --ignored
```

Foram conferidos à mão os discos em ext4, btrfs (com um subvolume), xfs, FAT32 e exFAT, ligados e ejetados com o serviço no ar, e o serviço ligado pelo systemd. Os discos eram arquivos montados como disco. Faltou testar num computador só com Linux, com um pendrive de verdade, em outra distribuição e com um núcleo mais antigo que o 6.18.
