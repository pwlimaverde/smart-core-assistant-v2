-- Padrões globais de IA, fim da permissão automática por papel e um texto vencido.
--
-- Cada troca só acontece onde o valor ainda é o que a migration original gravou,
-- com provedor e modelo conferidos JUNTOS: quem já escolheu outro par não muda.

-- `gpt-4o` e `gpt-4o-mini` saem do ar em 14/01/2027 e `whisper-1` em 26/02/2027
-- (página de desligamentos da OpenAI, conferida em 27/12/2026).
CREATE TEMP TABLE troca_de_padrao (
    chave_provedor TEXT, provedor_antigo TEXT, provedor_novo TEXT,
    chave_modelo   TEXT, modelo_antigo   TEXT, modelo_novo   TEXT
) ON COMMIT DROP;

INSERT INTO troca_de_padrao VALUES
    -- `-br-sp`: inferência no Brasil. É texto de conversa de cliente.
    ('LLM_CLASS', 'ChatOpenAI', 'ChatMaritaca',
     'MODEL', 'gpt-4o-mini', 'S5-br-sp'),
    ('LLM_RESERVA_CLASS', '', 'ChatGoogleGenerativeAI',
     'LLM_RESERVA_MODEL', '', 'gemini-3.5-flash-lite'),
    ('VISION_PROVIDER', 'openai', 'google',
     'VISION_MODEL', 'gpt-4o', 'gemini-3.5-flash-lite'),
    ('TRANSCRIPTION_PROVIDER', 'openai', 'groq',
     'TRANSCRIPTION_MODEL', 'whisper-1', 'whisper-large-v3-turbo');
-- Embeddings ficam: a coluna é vector(1536) e o modelo não tem data de saída.

-- Só os pares em que as DUAS chaves ainda têm o valor antigo.
DELETE FROM troca_de_padrao t
 WHERE NOT EXISTS (SELECT 1 FROM settings_manager_coresettings s
                    WHERE s.key = t.chave_provedor AND s.value = t.provedor_antigo)
    OR NOT EXISTS (SELECT 1 FROM settings_manager_coresettings s
                    WHERE s.key = t.chave_modelo AND s.value = t.modelo_antigo);

UPDATE settings_manager_coresettings s
   SET value = t.provedor_novo, updated_at = NOW()
  FROM troca_de_padrao t
 WHERE s.key = t.chave_provedor;

UPDATE settings_manager_coresettings s
   SET value = t.modelo_novo, updated_at = NOW()
  FROM troca_de_padrao t
 WHERE s.key = t.chave_modelo;

UPDATE settings_manager_coresettings
   SET description = 'Classe padrão do LLM (ex: ChatMaritaca, ChatGoogleGenerativeAI, ChatGroq, ChatOpenAI).'
 WHERE key = 'LLM_CLASS'
   AND description = 'Classe padrão do LLM (ex: ChatOpenAI, ChatGroq).';

UPDATE settings_manager_coresettings
   SET description = 'Modelo do provedor de reserva (ex.: gemini-3.5-flash-lite). Vazio = sem reserva.'
 WHERE key = 'LLM_RESERVA_MODEL'
   AND description = 'Modelo do provedor de reserva (ex.: gemini-2.5-flash-lite). Vazio = sem reserva.';

-- A flag nunca foi lida pelo servidor nem pelos aplicativos.
DELETE FROM feature_flags WHERE key = 'chat_gpt_4o';

-- O texto da 0075 falava em cota gratuita, que a plataforma não usa mais.
UPDATE settings_manager_coresettings
   SET description = 'Sugestão de escrita por IA no chat, padrão das empresas: bloqueada, desligada (cada atendente liga) ou ligada. Gera custo no provedor de IA; use só chave com cobrança ativa, em que os textos não servem para treino.'
 WHERE key = 'SUGESTAO_ESCRITA_MODO'
   AND description LIKE '%cota gratuita%';

-- Quem não tem permissão explícita passa a só ler. Contagem de 27/12/2026: nenhum
-- vínculo nem convite depende do papel, na dev e na produção. Voltar atrás é
-- gravar `true` na configuração geral.
INSERT INTO settings_manager_coresettings (key, value, description) VALUES
    ('AUTH_FALLBACK_ROLE_HABILITADO', 'false',
     'Se true, quem não tem permissão explícita recebe a do papel, inclusive escrita. Se false, só leitura.')
ON CONFLICT (key) DO NOTHING;
