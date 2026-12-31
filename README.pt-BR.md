<p align="center">
  <img src="assets/snout.png" width="128" alt="A logo do Snout, um focinho de gato âmbar com as bochechas claras">
</p>

<h1 align="center">Snout</h1>

<p align="center">
  <b>Busca instantânea de arquivos no Windows e no Linux, com pouca memória.</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/vers%C3%A3o-0.1.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Versão 0.1.0">
  <img src="https://img.shields.io/badge/Windows-11-f2b33d?style=flat-square&labelColor=4a4640" alt="Windows 11">
  <img src="https://img.shields.io/badge/Linux-Wayland_e_X11-f2b33d?style=flat-square&labelColor=4a4640" alt="Linux, no Wayland e no X11">
  <img src="https://img.shields.io/badge/feito_em-Rust-f2b33d?style=flat-square&labelColor=4a4640" alt="Feito em Rust">
  <img src="https://img.shields.io/badge/mem%C3%B3ria_da_janela-4%2C4_MB-f2b33d?style=flat-square&labelColor=4a4640" alt="Memória da janela: 4,4 MB">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-GPL_3.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Licença: GPL 3.0"></a>
</p>

<p align="center">
  <a href="#instalar">Instalar</a> ·
  <a href="#buscar">Buscar</a> ·
  <a href="#como-funciona">Como funciona</a> ·
  <a href="#desenvolver">Desenvolver</a> ·
  <a href="#documentação">Documentação</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <img src="docs/pt-BR/janela.png" alt="A janela do Snout procurando por &quot;vi&quot; numa pasta de demonstração">
</p>

O Snout procura em todos os discos do computador e refaz a lista a cada letra digitada. A ideia é ter o que o [Everything](https://www.voidtools.com) faz de melhor gastando o mínimo de memória possível, e com a minha cara. É um projeto à parte, escrito do zero em Rust e sem ligação com a voidtools.

O nome é focinho em inglês: ele fareja o arquivo e aponta onde está.

## O que ele faz

- Acha por nome, pasta, extensão, tamanho, data e atributos, com curingas, "ou", "não" e expressões regulares.
- Lê o texto dentro de PDFs, documentos do Office e código, e os dados de fotos, músicas e vídeos.
- Encontra arquivos repetidos e pastas vazias.
- Mostra os resultados em lista ou em miniaturas, com um painel para ver o arquivo sem abrir.
- Renomeia, copia, move e exclui, um item ou vários de uma vez.
- Guarda buscas favoritas e recentes, e abre várias em abas.
- Também responde no terminal e, se você ligar, no navegador.

![As fotos da pasta de demonstração em miniaturas](docs/pt-BR/janela-grade.png)

A interface está em português e em inglês, conforme o sistema. Cada função está explicada em [docs/pt-BR/recursos.md](docs/pt-BR/recursos.md).

## Perto do Everything

Medi os dois no meu computador, com cerca de 800 mil arquivos no Snout e 930 mil na lista do Everything 1.5. A memória soma o serviço e a janela aberta.

| | Snout | Everything |
|---|---|---|
| Memória privada | 6,3 a 8,1 MB | 90,4 a 168,6 MB |
| Busca por nome | 2,5 a 2,8 ms | 1,7 a 3,1 ms |
| Busca por caminho | 4,4 a 7,4 ms | 2,7 a 20,8 ms |
| Expressão regular | 7,1 a 8,0 ms | 13 a 42 ms |

A busca por caminho foi medida depois, com 1,2 milhão de itens nos dois, e conforme o que se procura um ou outro sai na frente. Nas buscas por tamanho e data ganha o Everything: o Snout abre mão de alguns milissegundos para não guardar mais listas na memória. As condições e os outros números estão em [docs/pt-BR/medidas.md](docs/pt-BR/medidas.md).

## Instalar

Ainda não há versão pronta para baixar. No Windows, para gerar o instalador é preciso ter o Rust estável com as ferramentas de compilação da Microsoft:

```powershell
powershell -ExecutionPolicy Bypass -File package.ps1
```

No fim o script mostra onde ficou o `snout-setup.exe`, um arquivo de 5 MB com tudo dentro. Ele pede administrador uma vez, para registrar o serviço que lê os discos, e o Snout aparece no menu Iniciar. Para remover, use a lista de aplicativos do Windows.

No Linux, `sh package.sh` gera um `.deb`, para Ubuntu, Debian e parecidos, e um `.tar.gz` para os outros. O que precisa estar instalado antes, e como instalar e remover, está em [docs/pt-BR/linux.md](docs/pt-BR/linux.md#instalar).

## Buscar

| Escrevendo | Acha |
|---|---|
| `foto praia` | nomes com os dois pedaços, em qualquer ordem |
| `"nota fiscal"` | o trecho inteiro, com o espaço |
| `fotos\praia` | olha também a pasta |
| `*.jpg` ou `ext:jpg;png` | pela extensão |
| `foto\|vídeo` | um ou outro |
| `!backup` | tira o que tem isso no nome |
| `tamanho:>1gb` | pelo tamanho |
| `data:hoje` | pela data em que foi modificado |
| `conteúdo:"nota fiscal"` | pelo texto dentro do arquivo |
| `repetidos:` | os que têm outro com o mesmo nome e tamanho |

Os termos se juntam: `imagem: tamanho:>5mb data:2024 !backup`. F1 mostra mais exemplos, que funcionam com um clique. A linguagem completa está em [docs/pt-BR/busca.md](docs/pt-BR/busca.md), com os nomes em inglês do Everything, e as teclas em [docs/pt-BR/teclas.md](docs/pt-BR/teclas.md).

## Como funciona

Um serviço lê a tabela de arquivos do NTFS direto do disco, o que leva cerca de um segundo, e depois acompanha as mudanças pelo diário do próprio Windows. A janela é outro programa, sem privilégio nenhum: ela pergunta ao serviço e recebe só as linhas que estão na tela. Por isso gasta o mesmo com dez ou com setecentos mil resultados.

O índice guarda cada nome uma vez só e fica num arquivo que o Windows pode tirar da memória quando outro programa precisar. As decisões por trás disso estão em [docs/pt-BR/como-funciona.md](docs/pt-BR/como-funciona.md).

## Bom saber

- No Windows só foi testado no 11. No [Linux](docs/pt-BR/linux.md) ele faz quase tudo o que faz no Windows ([o que fica de fora](docs/pt-BR/linux.md#limites)), mas só rodou em telas virtuais.
- Em pendrives FAT32 ou exFAT e em pastas de rede não há diário para acompanhar. Uma mudança pode levar 15 segundos para aparecer no pendrive, e um minuto na rede.
- Um administrador vê pela busca os nomes dos arquivos de todas as contas do computador. As outras contas só veem o que podem abrir. O conteúdo é sempre o sistema que protege.
- O instalador não tem assinatura digital. Se ele vier da internet, o Windows avisa antes de abrir.

A lista inteira está em [docs/pt-BR/limites.md](docs/pt-BR/limites.md).

## Desenvolver

```powershell
cargo test
cargo run --example folder -- C:\alguma\pasta
cargo run
```

O exemplo `folder` faz o papel do serviço com uma pasta comum, sem administrador, e precisa ficar aberto num terminal enquanto a janela roda em outro. Se o Snout estiver instalado, pare antes o serviço `snout`, porque os dois usam o mesmo canal. O que cada teste cobre, e o que só foi conferido à mão, está em [docs/pt-BR/desenvolver.md](docs/pt-BR/desenvolver.md).

Para relatar um problema ou mudar alguma coisa, comece por [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentação

| Página | O que tem |
|---|---|
| [O que o Snout faz](docs/pt-BR/recursos.md) | cada função e o porquê das escolhas |
| [A linguagem de busca](docs/pt-BR/busca.md) | tudo o que o campo entende |
| [Teclas](docs/pt-BR/teclas.md) | os atalhos de fábrica |
| [Como funciona](docs/pt-BR/como-funciona.md) | o índice, o serviço, a janela e o instalador |
| [Memória e velocidade](docs/pt-BR/medidas.md) | as medições ao lado do Everything |
| [Limites conhecidos](docs/pt-BR/limites.md) | o que ele ainda não faz |
| [No Linux](docs/pt-BR/linux.md) | como instalar, o que já funciona e as medidas |
| [Para desenvolver](docs/pt-BR/desenvolver.md) | como rodar e testar |
| [O visual](docs/pt-BR/design.md) | cores, medidas e regras das telas |

## Licença

O Snout é um programa livre, pela [GNU GPL 3.0](LICENSE) ou qualquer versão mais nova: você pode usar, estudar, mudar e passar adiante, e quem distribuir uma versão modificada tem de publicar o código dela também.
