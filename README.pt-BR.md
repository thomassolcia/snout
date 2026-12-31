<p align="center">
  <img src="assets/snout.png" width="112" alt="A logo do Snout, um focinho de gato âmbar">
</p>

<h1 align="center">Snout</h1>

<p align="center">
  <b>Busca instantânea de arquivos para Windows e Linux, com pouca memória.</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/vers%C3%A3o-0.1.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Versão 0.1.0">
  <img src="https://img.shields.io/badge/Windows-11-f2b33d?style=flat-square&labelColor=4a4640" alt="Windows 11">
  <img src="https://img.shields.io/badge/Linux-Wayland_e_X11-f2b33d?style=flat-square&labelColor=4a4640" alt="Linux, no Wayland e no X11">
  <img src="https://img.shields.io/badge/feito_em-Rust-f2b33d?style=flat-square&labelColor=4a4640" alt="Feito em Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-GPL_3.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Licença: GPL 3.0"></a>
</p>

<p align="center">
  <a href="#instalar">Instalar</a> ·
  <a href="#buscar">Buscar</a> ·
  <a href="#documentação">Documentação</a> ·
  <a href="CONTRIBUTING.pt-BR.md">Contribuir</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/pt-BR/janela-clara.png">
    <img src="docs/pt-BR/janela.png" alt="O Snout procurando por &quot;vi&quot;">
  </picture>
</p>

O Snout acha qualquer arquivo do computador enquanto você digita. É inspirado no [Everything](https://www.voidtools.com) e escrito do zero em Rust.

## Recursos

- Busca por nome, pasta, tamanho, data ou pelo texto dentro do arquivo
- Curingas, expressões regulares, repetidos e pastas vazias
- Miniaturas e painel de visualização
- Renomeia, copia, move e exclui, um ou vários de uma vez
- Abas, favoritos e histórico
- Linha de comando, e uma página no navegador se você ligar
- Português e inglês, claro e escuro

![Resultados da busca em miniaturas](docs/pt-BR/janela-grade.png)

## Desempenho

| | Snout | Everything 1.5 |
|---|---|---|
| Memória, com a janela aberta | 6 a 8 MB | 90 a 169 MB |
| Busca por nome | 2,5 a 2,8 ms | 1,7 a 3,1 ms |
| Expressão regular | 7 a 8 ms | 13 a 42 ms |
| Arquivo novo na tela | 6 ms | 5 ms |

O Everything ainda responde mais rápido durante a digitação, e por tamanho e data. Veja [como foi medido](docs/pt-BR/medidas.md).

## Instalar

Baixe a última versão na [página de versões](https://github.com/thomassolcia/snout/releases).

- **Windows 11**: abra o `snout-setup.exe`. Ele ainda não tem assinatura, então o Windows pode mostrar um aviso. Escolha "Mais informações" e "Executar assim mesmo".
- **Ubuntu, Debian e parecidos**: `sudo apt install ./snout_*.deb`
- **Outros sistemas Linux**: extraia o `.tar.gz` e rode `sudo sh install.sh` dentro dele.

Para compilar com o [Rust](https://rustup.rs) estável, rode o `package.ps1` no Windows, com as ferramentas de compilação C++ da Microsoft, ou o [`package.sh`](docs/pt-BR/linux.md#compilar) no Linux.

## Buscar

| Digite | Para achar |
|---|---|
| `foto praia` | as duas palavras, em qualquer ordem |
| `foto\|vídeo` | uma ou outra |
| `!backup` | nomes sem essa palavra |
| `*.jpg` | pela extensão |
| `fotos\praia` | parte do caminho |
| `tamanho:>1gb` | pelo tamanho |
| `data:hoje` | pela data |
| `conteúdo:contrato` | pelo texto de dentro |
| `repetidos:` | repetidos |

Misture à vontade: `imagem: tamanho:>5mb data:2024 !backup`. Tem mais no [guia de busca](docs/pt-BR/busca.md), ou aperte F1 no app.

## Documentação

- [Recursos](docs/pt-BR/recursos.md)
- [Guia de busca](docs/pt-BR/busca.md)
- [Teclas](docs/pt-BR/teclas.md)
- [Linux](docs/pt-BR/linux.md)
- [Como funciona](docs/pt-BR/como-funciona.md)
- [Limites conhecidos](docs/pt-BR/limites.md)

## Contribuir

Relatos de problema e pull requests são bem-vindos. Comece pelo [guia de contribuição](CONTRIBUTING.pt-BR.md).

## Licença

[GPL 3.0 ou posterior](LICENSE). O Snout não tem ligação com a voidtools.
