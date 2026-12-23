# Informações auxiliares — Maritaca como padrão de texto da dev

Consulta em 2026-12-23. Preços e limites mudam: conferir a fonte antes de decidir de novo.

## O que cada provedor entende

| Entrada | Maritaca | Gemini (Google) | Groq |
|---|---|---|---|
| Texto | Sim (família S5: 1M de contexto) | Sim | Sim |
| Imagem | Só OCR: "o modelo recebe o texto extraído, não a imagem original" (PNG e JPEG) | Sim | Sim, até 3 imagens por pedido (`qwen/qwen3.8-27b`) |
| PDF | Extração de texto com OCR, até 50 MB por requisição | Sim | Não documentado |
| Áudio | Não documentado | Sim | Sim: Whisper; flac, mp3, mp4, m4a, ogg, wav, webm |
| Vídeo | Não documentado | Sim, com o áudio do vídeo | Não documentado |

Foto de cliente costuma ser arte, produto ou defeito, sem texto: OCR não serve para isso.

## Custo

| Uso | Modelo | Preço |
|---|---|---|
| Texto | `S5` | R$ 0,50 entrada / R$ 2,50 saída por 1M |
| Texto, processado no Brasil | `S5-br-sp` | R$ 0,65 / R$ 3,25 por 1M (30% a mais) |
| OCR da Maritaca | nível `medium` | R$ 0,02 por página |
| Imagem e vídeo | `gemini-2.5-flash-lite` | US$ 0,10 entrada / US$ 0,40 saída por 1M |
| Imagem e vídeo | `gemini-3.1-flash-lite` | US$ 0,25 / US$ 1,50 por 1M; desligamento em 07/05/2027 |
| Imagem e vídeo | `gemini-3.5-flash-lite` | US$ 0,30 / US$ 2,50 por 1M |
| Áudio | `whisper-large-v3-turbo` | US$ 0,04 por hora; mínimo cobrado de 10 s |
| Áudio | `whisper-large-v3` | US$ 0,111 por hora |

- Vídeo no Gemini: cerca de 300 tokens por segundo (100 em resolução baixa), com o áudio.
- O `gemini-2.5-flash-lite` não tem data de desligamento anunciada. O substituto, quando houver, é o `gemini-3.5-flash-lite`.
- Groq: 25 MB por arquivo na cota gratuita e 100 MB na paga.

## Maritaca — pontos de integração

- Compatível com o cliente da OpenAI em `https://chat.maritaca.ai/api`; a Responses API é a recomendada.
- `reasoning_effort`: o padrão é o máximo e é cobrado como saída. O código envia `none`.
- A família S5 ignora a temperatura: 0,7 sem raciocínio.
- Saída estruturada: `minimum` e `maximum` são aceitos sem garantia; violação volta como erro 400, que aciona a reserva.
- Limites do S5 sem compra de créditos: 60 requisições, 128 mil tokens de entrada e 10 mil de saída por minuto. Com qualquer compra: 1.000, 2 milhões e 200 mil.

## Fontes

- Maritaca: docs.maritaca.ai/pt/ `modelos`, `precos`, `files`, `responses-api`, `raciocinio`, `structured-outputs`, `rate-limits`
- Google: aistudio.google.com/docs/ `pricing`, `deprecations`, `video-understanding`
- Groq: console.groq.com/docs/ `speech-to-text`, `vision`, `deprecations`
