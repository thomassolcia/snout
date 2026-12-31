# Limites conhecidos

**Discos**

- No Windows, FAT32, exFAT e pastas de rede não avisam o que muda. Um arquivo novo pode levar 15 segundos para aparecer, ou um minuto na rede.
- CDs e imagens ISO não entram no índice.
- Um arquivo que um programa mantém aberto, como um log, só ganha o tamanho novo quando é fechado.

**Busca**

- `conteúdo:` não lê texto em imagens nem em PDF digitalizado.
- `conteúdo:` e as propriedades não se juntam a um pedaço de nome com `|`.
- As expressões regulares não têm referência a grupos nem olham para a frente ou para trás.
- Repetidos são comparados por nome e tamanho, não pelo conteúdo.

**Janela**

- Até 30 favoritos, 30 pastas fora da busca e 5 mil itens renomeados por vez.
- A página do navegador não tem HTTPS nem usuários separados.

**Privacidade**

- O tamanho total de uma pasta fechada aparece para as contas que não podem abri-la.

**Windows**

- Testado só no Windows 11, com processadores Intel e AMD de 64 bits. Não há versão para ARM.
- O instalador não é assinado, então o Windows mostra um aviso quando ele vem da internet.

Os do Linux estão na [página dele](linux.md#limites).
