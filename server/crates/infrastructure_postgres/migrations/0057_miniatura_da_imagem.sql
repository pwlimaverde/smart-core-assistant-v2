-- F5 do plano bot-por-contato-e-miniatura — miniatura da imagem no chat.
--
-- Chave no R2 da miniatura JPEG (`JPEGThumbnail`, até 16 KB) que o WhatsApp
-- manda junto com a imagem. O chat a mostra enquanto a imagem completa não
-- baixa. Gravada pelo pipeline de mídia junto com `arquivo_midia` e purgada
-- junto com ela pela retenção (`midia_purgada_em` vale para as duas).
ALTER TABLE oraculo_mensagem
    ADD COLUMN IF NOT EXISTS arquivo_miniatura VARCHAR(255);

COMMENT ON COLUMN oraculo_mensagem.arquivo_miniatura IS
    'Chave no R2 da miniatura JPEG da imagem; purgada junto com arquivo_midia';
