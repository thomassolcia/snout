# Como contribuir

Obrigado por ajudar! Issues e pull requests são bem-vindos em português ou inglês ([read in English](CONTRIBUTING.md)).

## Relatar um problema

Abra uma [issue](https://github.com/thomassolcia/snout/issues/new/choose) com o seu sistema, a versão do Snout e os passos para ver o problema.

Achou uma falha de segurança? [Relate em particular](https://github.com/thomassolcia/snout/security/advisories/new), por favor.

## Rodar o projeto

Você precisa do [Rust](https://rustup.rs) estável e, no Windows, das ferramentas de compilação C++ da Microsoft. No Linux, siga [estes passos](docs/pt-BR/linux.md#compilar).

No Windows, dá para abrir a janela sobre uma pasta de teste, sem administrador:

```powershell
cargo run --example folder -- C:\alguma\pasta
cargo run
```

Use um terminal para cada um. Se o Snout estiver instalado, pare antes o serviço `snout`.

## Enviar uma mudança

1. Crie uma branch e faça a mudança, com um teste. Se for um defeito, comece por um teste que falha.
2. Rode a conferência: `powershell -ExecutionPolicy Bypass -File check.ps1` no Windows ou `sh check.sh` no Linux. A primeira também testa o Linux pelo WSL; `-WindowsOnly` pula essa parte.
3. Abra um pull request dizendo o que mudou e por quê.

Tenha em mente:

- Memória vem primeiro. Uma dependência nova precisa de um bom motivo.
- Texto do app e da documentação vai nas duas línguas.
- As telas seguem as [regras do visual](docs/pt-BR/design.md).

Ao contribuir, você concorda em licenciar o seu trabalho sob a [GPL 3.0 ou posterior](LICENSE).
