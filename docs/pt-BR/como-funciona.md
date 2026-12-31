# Como funciona

O Snout são três programas:

- `snout-service` cuida do índice e responde às buscas. Fica em segundo plano.
- `snout` é a janela. Ela pede ao serviço só as linhas que estão na tela.
- `snout-cli` faz a mesma busca no terminal.

Fechar a janela encerra o processo dela.

## O índice

No Windows, o serviço lê a tabela de arquivos do NTFS direto do disco, em cerca de um segundo, e depois acompanha o diário de mudanças do próprio Windows. No Linux, ele abre as pastas uma a uma e escuta o `fanotify`. Discos sem esses avisos são relidos de tempos em tempos.

Três escolhas deixam tudo pequeno:

- Cada nome é guardado uma vez, em ordem alfabética.
- Os caminhos não são guardados. São montados na hora.
- O índice é um arquivo mapeado, que o sistema pode tirar da memória.

As mudanças vão para uma lista curta na memória, que de tempos em tempos vira um índice novo.

## Privacidade

- Seus arquivos e suas buscas nunca saem do seu computador.
- Uma vez por dia o Snout pergunta ao GitHub o número da versão mais nova. Dá para desligar nas Opções.
- Administradores veem o nome de todos os arquivos. As outras contas só acham o que alcançariam abrindo as pastas. No Linux, só o root vê tudo.
- O serviço nunca abre os seus arquivos. A busca dentro deles usa as suas próprias permissões.
- No Windows, o serviço roda como SYSTEM, abre mão dos privilégios que não usa e não aceita conexão de outro computador.

## A interface

A janela usa os controles do próprio Windows e, no Linux, se desenha sozinha. Não há navegador nem biblioteca de interface nela: uma versão de teste para Linux, feita com GTK 4, usou 20 MB, contra 0,9 MB desta.
