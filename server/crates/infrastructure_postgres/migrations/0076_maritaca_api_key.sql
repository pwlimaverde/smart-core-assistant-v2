-- Chave da Maritaca (LLM brasileiro), provedor opcional do robô e da sugestão de
-- escrita.
--
-- É da PLATAFORMA, como a `TYPESAFE_API_KEY`: uma conta para todos os tenants,
-- sem chave por tenant. Vazia = provedor inativo. Cadastrar a chave não troca o
-- provedor de ninguém: isso é feito em `LLM_CLASS`/`MODEL` (da empresa ou
-- globais) ou em `SUGESTAO_ESCRITA_LLM_CLASS`/`SUGESTAO_ESCRITA_MODEL`.
INSERT INTO settings_manager_coresettings (key, value, encrypted, description) VALUES
    ('MARITACA_API_KEY', '', TRUE,
     'Chave da plataforma na Maritaca. Uma conta para todos os tenants. Vazia = provedor inativo. Só é usada onde o provedor escolhido for ChatMaritaca. Gera cobrança.')
ON CONFLICT (key) DO NOTHING;
