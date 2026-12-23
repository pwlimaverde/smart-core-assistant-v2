-- Maritaca (LLM brasileiro) como provedor de texto e a reserva automática do
-- provedor de texto.
--
-- A chave é da PLATAFORMA, como a `TYPESAFE_API_KEY`: uma conta para todos os
-- tenants, sem chave por tenant. Vazia = provedor inativo. A migração não troca o
-- provedor de ninguém: isso é feito em `LLM_CLASS`/`MODEL` (da empresa ou
-- globais) ou em `SUGESTAO_ESCRITA_LLM_CLASS`/`SUGESTAO_ESCRITA_MODEL`.
--
-- A reserva nasce vazia (desligada) e só atua quando é de outro provedor e a
-- chave dele está cadastrada.
INSERT INTO settings_manager_coresettings (key, value, encrypted, description) VALUES
    ('MARITACA_API_KEY', '', TRUE,
     'Chave da plataforma na Maritaca. Uma conta para todos os tenants. Vazia = provedor inativo. Só é usada onde o provedor escolhido for ChatMaritaca. Gera cobrança.'),
    ('LLM_RESERVA_CLASS', '', FALSE,
     'Provedor de texto que assume quando o principal falha ou demora mais de 4 s (ex.: ChatGoogleGenerativeAI). Vazio = sem reserva.'),
    ('LLM_RESERVA_MODEL', '', FALSE,
     'Modelo do provedor de reserva (ex.: gemini-2.5-flash-lite). Vazio = sem reserva.')
ON CONFLICT (key) DO NOTHING;
