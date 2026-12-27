-- Reserva da visão e da transcrição no Google, outro modelo da mesma conta que já
-- lê as mídias: nenhum operador novo recebe foto ou áudio de cliente. Só vale com a
-- chave do Google cadastrada. Vazio desliga.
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
