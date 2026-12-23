# 48 — Plano: Maritaca como padrão de texto da dev

> **Status:** concluído na dev; produção não alterada.
> **Canonizado:** a fonte da verdade é `.context/plans/maritaca-padrao-dev.md` (plano completo e info_aux na pasta `.context/plans/maritaca-padrao-dev/`); este arquivo é cópia de referência.

---

# Plano completo — Maritaca como padrão de texto da dev

Slug: `maritaca-padrao-dev` · revisão 1 em 2026-12-23 · base: `dev` em `95919afc` · branch `feature/maritaca-provedor`.
Referências externas: `.context/plans/maritaca-padrao-dev/info_aux_maritaca-padrao-dev.md`.

> **Estado em 2026-12-23:** F1 a F6 concluídas na dev (`v0.2.5-beta.60` e `v0.2.5-beta.61`). Padrão de texto e reserva gravados e conferidos na configuração publicada.
> **Medido:** RPC `Responder` inteira pelo motor Jev em 3,1 s na primeira chamada depois do deploy (leitura 0,27 s, redação 0,64 s, conferência 0,18 s), com uma saudação sintética. Reserva em 0,8 s, com o principal inacessível de propósito.
> **Não medido:** qualidade das respostas em conversa real, escalada, latência em horário de pico e a sugestão de escrita (plano 46, F8).

## 1. Pedido

1. Maritaca como provedor selecionável, com o Jev mantido.
2. Maritaca como provedor e modelo padrão de **texto** da dev.
3. Decidir imagem, vídeo e áudio pela documentação de cada provedor.
4. Gravar o novo padrão no banco da dev.

## 2. Decisões

| Função | Padrão na dev | Motivo em uma linha |
|---|---|---|
| Texto (redação do robô, análise e pesquisa pela LLM, resumo de áudio, sugestão) | `ChatMaritaca` / `S5-br-sp` | português, inferência no Brasil, R$ 0,65 / R$ 3,25 por 1M de tokens |
| Reserva do texto | `ChatGoogleGenerativeAI` / `gemini-3.5-flash-lite` | outro fornecedor, chave cadastrada e cota separada da leitura de mídia (a cota gratuita é por modelo) |
| Decisões do robô | Jev (inalterado) | pedido do dono |
| Imagem e PDF | Google / `gemini-2.5-flash-lite` (inalterado) | a Maritaca só extrai texto por OCR e não vê a imagem |
| Vídeo | Google / `gemini-2.5-flash-lite` (inalterado) | único dos três que lê vídeo, com o áudio incluído |
| Áudio | Groq / `whisper-large-v3-turbo` (inalterado) | aceita o ogg do WhatsApp; a Maritaca não documenta áudio |
| Embeddings | OpenAI (inalterado) | trocar exige recalcular toda a base; fora do pedido |

A comparação completa, com custos e limites, está no info_aux.

## 3. Riscos encontrados na análise

- **Modelo por empresa.** A configuração do Jev guarda só o **nome** do modelo de redação e de escalada. A empresa da dev tem `gemini-*` ali: com o provedor trocado, a Maritaca receberia um nome que não existe. O código passa a ignorar o nome que não é do provedor; a reserva fica sempre com `LLM_RESERVA_MODEL`. A configuração da empresa não muda.
- **Prazo.** O worker espera 8 s pela resposta. O principal tem uma tentativa e 4 s; depois disso a reserva assume. Medido em 2026-12-23: 0,8 s numa resposta curta com saída estruturada.
- **Cota da reserva.** A chave do Google da dev é gratuita, com teto diário por modelo (20 no `gemini-2.5-flash-lite`, já esgotado em 2026-12-23 pela leitura de mídia). A reserva cobre falhas pontuais, não uma queda longa. Sem ela, vale o texto de falha da empresa (`msg_fallback`).
- **Privacidade.** Na cota gratuita o Google pode usar o conteúdo para melhorar os produtos. Vale para a reserva e para a leitura de mídia, como já valia antes.

## 4. Fases

| Fase | O que | Aceite |
|---|---|---|
| F1 | Provedor Maritaca nos dois motores (branch existente) | testes da fábrica e da sugestão |
| F2 | Reserva automática: `llm/reserva.py`, `LlmProviderSpec.reserva`, `LLM_RESERVA_CLASS` e `LLM_RESERVA_MODEL` (migração 0076, vazias) | falha, demora e saída fora do schema acionam a reserva; a sugestão de escrita não usa |
| F3 | Modelo por empresa compatível com o provedor | nome de outro provedor é ignorado |
| F4 | CI, review, merge e deploy da dev | pipeline verde e smoke |
| F5 | Configuração da dev, nesta ordem: backup, chave, reserva, conferência da reserva, padrão | cópia publicada no Redis com principal e reserva |
| F6 | Validação com frase sintética (até 3 chamadas) e leitura dos logs | resposta sem erro de autenticação |

## 5. Como a reserva funciona

- Só entra se for de **outro** provedor e tiver chave e modelo. Provedor igual, ou campo vazio: sem reserva.
- Qualquer falha do principal aciona: rede, 401, 429, 5xx, prazo e saída fora do schema.
- Registro: log `provedor de LLM falhou; usando a reserva` (tipo do erro e status, sem conteúdo) e a métrica `smartcore_ia_llm_reserva_total{provedor,reserva}`.
- Sugestão de escrita fica **fora**: quem digita não espera, e o texto não vai a um segundo provedor.
- Limite conhecido: com o principal lento **e** escalada na mesma mensagem, a resposta passa dos 8 s e o worker repete a chamada.
- Limite conhecido: empresa com só `model` próprio herda a classe global. Ao preencher um dos dois campos, preencher o outro.
- Limite conhecido: o `modelo_llm` gravado na decisão é o do principal, mesmo quando a reserva respondeu.

## 6. Voltar atrás

Configurações globais: `LLM_CLASS=ChatGoogleGenerativeAI` e `MODEL=gemini-2.5-flash-lite`. Vale em segundos, sem deploy. O backup da tabela fica em `/opt/smartcore/dev/backups-deploy/coresettings-pre-maritaca-*.dump`.

## 7. Fora do escopo

Produção, ligar a sugestão de escrita, ativar cobrança no Google e trocar embeddings.
