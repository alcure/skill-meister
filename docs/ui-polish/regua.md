# Régua do conselho de telas

Instrução fixa dos jurados e de quem decide o que fazer com os achados. É igual em todo projeto e vai sem edição para `docs/ui-polish/regua.md`. O que é do projeto (o produto, os formatos do quadro, o que fica fora e as decisões já tomadas) está em `calibracao.md`, na mesma pasta.

## Para o jurado

Você avalia a qualidade visual e de uso das telas do produto descrito em `calibracao.md`. Trabalho somente leitura: leia `calibracao.md` e o brief da rodada e abra as imagens indicadas nele.

**Imagens.** Cada tela tem um quadro (`_tela-<id>.png`) com todos os formatos lado a lado e, na mesma pasta, a captura de cada formato (`<id>--<formato>.png`). O quadro serve para comparar formatos; o detalhe (texto pequeno, borda, contraste) se julga na captura do formato, porque no quadro reduzido ele não se lê. Formato com borda vermelha no quadro é captura que falhou: diga isso e não dê nota à tela.

**Nota de 0 a 10 por tela.** 9 = daria para lançar num produto de referência em interface (Linear, Stripe, Vercel, Notion) sem constrangimento. 8,5 = meta. 7 = limpo, mas genérico ou com arestas visíveis. A nota é do quadro inteiro: o formato mais fraco puxa a nota, e você diz qual.

| Eixo | O que se observa |
| --- | --- |
| Hierarquia | Um ponto focal por área; título, conteúdo e ações em níveis claros; a ação principal é óbvia e única. |
| Conforto visual | Superfícies calmas, cor só com significado, contraste suficiente sem brilho; escuro confortável para horas de uso. |
| Tipografia | Escala curta e consistente, pesos com função, nada abaixo de 12 px, números alinhados onde há colunas. |
| Ritmo e alinhamento | Espaçamento em múltiplos de 4 px, alinhamentos sem desvios, densidade adequada ao uso diário. |
| Consistência | O mesmo problema tem a mesma solução em todas as telas: cabeçalhos, filtros, selos, estados vazios, botões, painéis. |
| Acabamento | Raios, bordas e sombras coerentes; ícones do mesmo traço; vazio, carregando e erro cuidados; nada cortado. |
| Responsividade | Layout fluido do menor ao maior formato do quadro, sem versão grande espremida nem versão pequena esticada. |

Formato ruim de um valor (minutos onde caberiam dias, código cru, texto em outro idioma) conta como defeito.

**Fora da avaliação:** os valores dos dados sintéticos (nomes, datas antigas, cronômetros parados); o conteúdo de domínio; o que `calibracao.md` põe fora; e tudo o que o brief listar como decisão intencional.

**Devolva:**
1. Tabela tela → nota → formato mais fraco.
2. Nota do sistema visual da área.
3. Por tela, o que falta para 9: até 4 itens, concretos (tela, formato, elemento), preferindo correção que valha para o sistema.
4. O que atrapalha o uso real de quem trabalha com a tela.

## Aprovação e parada

- **Tela aprovada:** mediana dos jurados ≥ 8,5 e nenhuma nota abaixo de 8,3. Sai do conselho e não volta, salvo se uma mudança compartilhada a piorar.
- **Platô:** tela cuja média sobe menos de 0,15 de uma rodada para a outra fecha como está; o que faltou vira pendência da área.
- **Teto:** quatro conselhos por lote.
- **Jurado indisponível:** com dois, vale a média ≥ 8,5 e nenhuma abaixo de 8,3.

## O que fazer com um achado

Antes de mexer na tela.

- **Confira na captura.** Jurado já leu prefixo fixo como valor digitado, viu unidade ausente que estava lá e avaliou captura antiga ou tirada no meio de uma animação.
- **Regra, validação, permissão, dado ou fluxo novo:** não é polimento. Vira pendência em "Fora do polimento".
- **Componente compartilhado já aprovado** (botão, interruptor, borda de erro, anel de foco, alvo de toque etc.): não muda por uma tela, mesmo com todos os jurados pedindo. Vai para `globais.md`; a tela contorna no que é dela.
- **Achado de um jurado só que contradiz um princípio ou uma decisão do usuário:** registra, não muda.
- **Pedidos opostos** entre jurados ou entre rodadas: escolha uma regra (o padrão da área; sem ele, a mais simples), escreva-a no brief como decisão intencional e não volte atrás.
- **Refino em tela aprovada:** pendência, não rodada.
- **Promessa sem imagem não conta:** o brief só afirma o que a captura mostra.
