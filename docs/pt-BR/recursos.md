# Recursos

## Busca

- O resultado muda a cada letra, por nome, pasta, tipo, tamanho, data ou atributos. Veja o [guia de busca](busca.md).
- `conteúdo:` procura dentro de documentos, PDFs e código.
- Fotos, músicas e vídeos podem ser achados pelo que está gravado neles, como tamanho em pixels, artista ou câmera.
- `repetidos:` acha arquivos repetidos e `vazia:` acha pastas vazias.
- Ctrl+J lista o que foi criado, renomeado, movido ou excluído.
- Discos externos entram na busca ao serem ligados. No Windows, pastas de rede podem ser postas nas Opções.

## Resultados

- Lista com as colunas que você escolher, ou miniaturas.
- Painel de visualização para fotos, vídeos, texto e PDF (Ctrl+Shift+P).
- Painel de pastas para procurar num lugar só (Ctrl+B).
- Abas e mais de uma janela.
- Temas claro, escuro e de alto contraste.

![O painel de visualização ao lado da lista](janela-painel.png)

## Arquivos

- Abre, copia, move, renomeia e exclui, um ou vários de uma vez.
- Renomeia vários com um modelo como `praia <001>`, mostrando o resultado antes.
- Exporta a lista para CSV, texto ou `.efu`, o formato do Everything.

![Quatro fotos renomeadas de uma vez](janela-renomear.png)

## Atalhos para buscas

- Ctrl+D guarda a busca nos favoritos.
- Alt+↓ mostra as últimas 20 buscas. Dá para limpar ou desligar.

## Fora da janela

Tudo aqui vem desligado, e você liga nas Opções.

- Um atalho que abre o Snout de qualquer lugar.
- Um ícone perto do relógio.
- "Pesquisar aqui" no botão direito do Explorer.
- Uma página de busca em `http://127.0.0.1:8321`. Outros aparelhos só entram com senha.

## Atualizações

Quando sai uma versão nova, um aviso aparece no fim da barra de menus. No Windows ele baixa e abre o instalador, e no Linux abre a página para baixar. Para conferir na hora, use Ajuda › Procurar atualizações.

## Linha de comando

```powershell
snout-cli ext:pdf "nota fiscal" -sort date -n 10
snout-cli "tamanho:>1gb" -export-csv grandes.csv
snout-cli conteúdo:contrato -json
```

As opções têm os mesmos nomes do `es.exe` do Everything. Para chamá-la pelo nome no Windows, ligue "“snout-cli” em qualquer terminal" nas Opções. Veja todas com `snout-cli -help`.
