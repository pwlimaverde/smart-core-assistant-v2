-- Reserva da visão e da transcrição no Google, que já é operador de mídia da
-- plataforma. Com ela, o áudio que a Groq não transcrever vai ao Google, e a empresa
-- que usa outro provedor de visão também passa a usá-lo quando o dela falhar. Só vale
-- com a chave do Google cadastrada. Vazio desliga.
INSERT INTO settings_manager_coresettings (key, value, encrypted, description) VALUES
    ('VISION_RESERVA_PROVIDER', 'google', FALSE,
     'Provedor que descreve imagem e vídeo quando o principal falha (google ou openai). Vazio = sem reserva. OpenAI leva a mídia a mais um operador e gera cobrança.'),
    ('VISION_RESERVA_MODEL', 'gemini-2.5-flash-lite', FALSE,
     'Modelo da reserva da visão. Sem efeito quando é o mesmo modelo do principal. Vazio = sem reserva.'),
    ('TRANSCRICAO_RESERVA_PROVIDER', 'google', FALSE,
     'Provedor que transcreve o áudio quando o principal falha (só google). Vazio = sem reserva.'),
    ('TRANSCRICAO_RESERVA_MODEL', 'gemini-2.5-flash-lite', FALSE,
     'Modelo da reserva da transcrição. Vazio = sem reserva.')
ON CONFLICT (key) DO NOTHING;

-- Onde o principal já é esse modelo, a reserva precisa ser outro.
UPDATE settings_manager_coresettings
   SET value = 'gemini-3.5-flash-lite', updated_at = NOW()
 WHERE key = 'VISION_RESERVA_MODEL' AND value = 'gemini-2.5-flash-lite'
   AND EXISTS (SELECT 1 FROM settings_manager_coresettings
                WHERE key = 'VISION_MODEL' AND value = 'gemini-2.5-flash-lite');
