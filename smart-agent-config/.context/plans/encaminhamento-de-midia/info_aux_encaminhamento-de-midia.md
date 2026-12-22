# Documentação auxiliar — Encaminhamento de mídia

> Coletado em 2026-12-22. Plano: `plano_completo_encaminhamento-de-midia.md`.

## Referências de produto
- WhatsApp, limites: até 5 pessoas ou grupos por vez; já encaminhada, só mais um grupo; "Encaminhada muitas vezes" após cadeia de 5 ou mais. https://faq.whatsapp.com/1053543185312573/
- WhatsApp, selo: https://blog.whatsapp.com/labeling-forwarded-messages (não trata do reenvio de mídia própria).
- Telegram, bots: ~1 msg/s por conversa, 20/min por grupo, ~30/s no total. https://core.telegram.org/bots/faq
- Chatwoot, pedido aberto: https://github.com/chatwoot/chatwoot/issues/11487
- Chatwoot, fork com a função (não é o projeto oficial): https://github.com/willianm18/chatwoot/pull/8 e https://github.com/willianm18/chatwoot/pull/12
- Intercom, pedido aberto: https://community.intercom.com/ideas/allow-forwarding-or-reusing-existing-conversation-attachments-without-manual-download-upload-14705
- Zendesk, conversas paralelas: https://developer.zendesk.com/api-reference/ticketing/side_conversation/side_conversation_attachment/

## Evolution Go 0.7.3 (código da tag, `pkg/sendMessage/service/send_service.go`)
- `POST /send/media`, cabeçalho `apikey`: `number`, `url`, `type`, `caption`, `filename`, `delay`, `forwardingScore`.
- `forwardingScore > 0` marca `IsForwarded` em imagem, vídeo, áudio e documento.
- Imagem: jpeg, png, webp. Vídeo: só mp4. Áudio: convertido para opus e enviado como mensagem de voz. Documento: livre.
- Registra a URL recebida em log de nível info.

## whatsmeow (observação da comunidade, não oficial)
- 1 a 3 s entre textos; mídia tem limite mais baixo, sem número. https://nicastelo.github.io/whatsmeow-node/docs/rate-limiting

## S3 / Cloudflare R2
- `CopyObject` implementado no R2, com `x-amz-copy-source` e `x-amz-metadata-directive`. https://developers.cloudflare.com/r2/api/s3/api/
- Cópia atômica de até 5 GB. https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html
- Central local: `doc_dev/libs/rust/aws_sdk_s3.md` (verificada em 2026-09-06, não cobre `CopyObject`; atualizar na F6). O Context7 não devolveu a lib; conferir `copy_object()` em docs.rs na F2.

## sqlx `PgListener`
- Notificações emitidas durante a queda da conexão se perdem, e a documentação não afirma que `recv` pode ser cancelado com segurança. Por isso o despertador é uma tarefa separada, não um `select!` com `recv`. https://docs.rs/sqlx/latest/sqlx/postgres/struct.PgListener.html
