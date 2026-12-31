# Como funciona

São dois programas principais. O `snout-service.exe` roda como serviço, mantém o índice dos discos em dia e responde às buscas. O `snout.exe` é a janela: pergunta tudo ao serviço e não precisa de administrador. Ela abre já com a lista em cerca de 50 ms, então não precisa ficar escondida esperando. Quem quiser pode escolher uma [combinação de teclas](recursos.md#opções) para abri-la de qualquer lugar, ou um [ícone perto do relógio](recursos.md#ícone-perto-do-relógio). A primeira vez demora mais, e logo depois de instalar chegou a 580 ms. Fechar a última janela encerra o processo.

## O índice

O NTFS guarda uma entrada por arquivo numa tabela única, a MFT. Ler essa tabela direto do volume é muito mais rápido do que abrir pasta por pasta, e é isso que permite indexar um disco inteiro em cerca de um segundo. Depois da primeira leitura, o motor acompanha o USN Journal, o diário em que o Windows anota cada mudança, e só lê tudo de novo se o diário tiver descartado alguma coisa.

O índice foi desenhado em volta da memória:

- Cada nome é guardado uma vez só, em ordem alfabética e sem repetir o começo que ele tem em comum com o anterior. Neste computador há menos nomes diferentes do que metade dos itens, então isso também deixa a busca mais curta.
- Os itens ficam na ordem dos nomes. A posição de um item já é a ordem alfabética dele, sem lista à parte.
- Pasta, tamanho e datas usam só os bits necessários. Os poucos valores grandes demais vão para uma lista separada em vez de alargar a coluna toda. Os atributos se repetem tanto que cada combinação é guardada uma vez, e o item leva só o número dela.
- O arquivo de índice é mapeado, não carregado. Se outro programa precisar de memória, o Windows descarta essas páginas e lê de novo quando fizer falta.

O caminho completo não é guardado em lugar nenhum. Numa busca como `src\*.rs` os nomes são lidos uma vez só: nessa leitura se anota o que o nome de cada pasta responde, e no fim cada item só precisa consultar a pasta em que está.

Quando entra mais uma letra no que já está digitado, o serviço olha só para o que a busca anterior achou, desde que tenha sido pouco e o disco não tenha mudado nesse meio-tempo. Senão ele lê todos os nomes de novo, o que leva poucos milissegundos.

O arquivo de índice não é alterado. O que muda depois fica numa lista pequena em memória, e de tempos em tempos tudo é gravado num índice novo.

Pendrives e HDs em FAT32 ou exFAT não têm nem a tabela nem o diário, e um disco em ReFS não tem a tabela. Neles só resta abrir pasta por pasta. O serviço relê um disco desses enquanto houver uma janela aberta, no máximo a cada 15 segundos, ou logo em seguida se o espaço livre mudou ou se foi o próprio Snout que mexeu num arquivo, e acerta no índice só o que está diferente. Uma leitura demorada descansa mais, para não ocupar o disco. Com a janela fechada ou minimizada ninguém relê nada.

Um disco que chega é lido à parte e somado ao índice pronto, e um que sai é retirado dele, sem reler os outros. Aqui um exFAT com 20 mil arquivos apareceu na busca 1,3 segundo depois de encaixado, e sumiu em menos de um depois de sair. Um pendrive ejetado e ainda encaixado é um caso à parte: ele mantém a letra, e o Windows continua respondendo por ele de memória. Por isso o serviço também pergunta ao aparelho, a cada 2 segundos com a janela aberta, se ainda há mídia nele. Se há vários itens selecionados nessa hora, a troca espera até dois minutos, para quem escolheu os arquivos e só então encaixou o pendrive não perder a seleção.

Uma linha do diário nunca é aplicada pelo que ela diz: o motor pergunta ao NTFS como o arquivo está naquele momento. Fica mais simples do que simular cada renomeação, e reler uma linha não causa problema.

## O serviço e a janela

Os dois conversam por um pipe com nome. Quem guarda o resultado da busca é o serviço, e a janela pede só o pedaço da lista que está na tela. Por isso ela gasta a mesma coisa com dez ou com setecentos mil achados.

Uma vez por segundo a janela pergunta o que mudou. Para um arquivo novo não depender disso, o serviço também espera pela próxima linha do diário de cada disco de dentro do computador. Se o nome que mudou pode estar na lista de alguma janela, ela é avisada por uma segunda conexão e pergunta na hora. Um programa que não para de gravar num arquivo da lista faria a busca recomeçar o tempo todo, então depois de alguns avisos seguidos a janela recebe no máximo quatro por segundo. Discos externos ficam de fora no Windows. [No Linux](linux.md) quem conta é o aviso do próprio sistema, que vale também para eles.

Ler um volume direto exige privilégio, e o serviço roda como SYSTEM. Isso pesou em algumas decisões:

- O executável fica em Arquivos de Programas e o índice numa pasta ao lado, fechada para usuários comuns.
- O serviço abre mão dos privilégios que não usa.
- Qualquer usuário do computador pode perguntar, mas só o sistema e administradores podem abrir a outra ponta do canal. Assim um programa comum não se passa pelo serviço. O canal não aceita conexão de outra máquina.
- As [pastas de rede](recursos.md#opções) quem lê é a janela, com a permissão de quem a abriu, e o serviço só mostra cada uma para essa pessoa. Quem diz quem está do outro lado do canal é o Windows, não a janela.
- Um disco externo é aberto só na hora da consulta. Com ele aberto o tempo todo, o Windows não deixaria removê-lo com segurança. Os de dentro do computador ficam abertos só enquanto há uma janela.

A janela usa os controles do próprio Windows, sem navegador embutido nem biblioteca de interface.

### O que cada conta vê

O serviço lê o disco inteiro, então cabe a ele não contar a uma pessoa o que é de outra. Quem é do grupo de administradores vê os nomes de tudo, mesmo com a janela aberta sem esse direito, porque para abrir qualquer pasta do computador só lhe falta um clique. As outras contas veem o que achariam abrindo as pastas uma por uma. Numa delas, `C:\Users\maria` continua na lista, porque quem abre `C:\Users` já vê esse nome, mas nada do que há lá dentro aparece: nem pelo nome, nem com `contém:`, nem entre os `repetidos:`. O aviso de arquivo novo passa pela mesma conferência, senão bastaria buscar um nome para saber quando outra pessoa mexe num arquivo com ele.

Quem decide é o Windows, com os grupos da conta e tudo o mais que as regras dele levam em conta. O NTFS guarda cada conjunto de permissões uma vez só e dá a ele um número, e o índice anota o número de cada pasta, o que ocupa uns 0,2 MB. Aqui, 177 mil pastas usam menos de mil conjuntos. Então o serviço pergunta uma vez por conjunto, o que leva cerca de 30 ms quando a janela abre, e uma permissão que muda chega pelo diário como qualquer outra mudança. Num disco em ReFS, ou num NTFS sem diário, esse número não existe, e as pastas que não são abertas a todos são perguntadas uma a uma. FAT32 e exFAT não têm permissões, e o que está neles aparece para todos.

Como a resposta de uma pasta vale para as outras do mesmo número, o serviço confere se abriu a pasta certa, e não um atalho posto no lugar dela, e se o número ainda é aquele. Sem uma resposta, a pasta conta como fechada.

## Instalar e remover

Precisa do Rust estável com as ferramentas de compilação da Microsoft. Para gerar o instalador:

```powershell
powershell -ExecutionPolicy Bypass -File package.ps1
```

O `snout-setup.exe` que sai daí é um arquivo só. Ele copia os programas para `C:\Program Files\Snout`, registra e liga o serviço, cria o atalho no menu Iniciar e entra na lista de aplicativos do Windows, por onde também se remove. Abrir de novo com uma versão mais nova atualiza e aproveita o índice.

![O instalador, aqui atualizando um Snout que já estava no computador](instalador.png)

A janela do instalador roda como a pessoa que a abriu, e só a cópia pede administrador. Assim o Snout que abre no fim não herda o privilégio. Para instalar sem janela, `snout-setup.exe --apply` num terminal de administrador.

Remover apaga o programa, o serviço, o índice, o histórico, os favoritos e as opções, e desfaz o que a pessoa ligou em Arquivo > Fora da janela. O Windows não deixa apagar um programa enquanto ele roda, então o próprio desinstalador vai para a pasta temporária do sistema e some quando o computador reiniciar. O registro do serviço fica em `data\service.log`, na pasta da instalação.
