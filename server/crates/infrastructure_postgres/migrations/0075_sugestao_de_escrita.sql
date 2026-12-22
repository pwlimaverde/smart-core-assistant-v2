-- Sugestão de escrita por IA no chat (plano 46).
--
-- Só acréscimos. O recurso nasce BLOQUEADO para todas as empresas: nenhuma
-- cobrança começa sem que um administrador mude o modo da empresa ou o global.

-- NULL = herda o global SUGESTAO_ESCRITA_MODO.
ALTER TABLE tenants_tenantconfig
    ADD COLUMN sugestao_escrita_modo VARCHAR(10)
    CHECK (sugestao_escrita_modo IN ('bloqueada', 'desligada', 'ligada'));

COMMENT ON COLUMN tenants_tenantconfig.sugestao_escrita_modo IS
    'bloqueada = ninguém usa; desligada = cada atendente liga para si; ligada = vale para todos, e cada um pode desligar. NULL herda SUGESTAO_ESCRITA_MODO.';

-- Preferência de cada atendente. O texto digitado NUNCA é gravado, aqui nem em
-- outro lugar: só se a pessoa quer ou não a sugestão.
CREATE TABLE oraculo_sugestao_escrita_pref (
    id             BIGSERIAL PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    user_id        INTEGER NOT NULL REFERENCES auth_user(id) ON DELETE CASCADE,
    -- NULL = vale para todas as conversas do usuário.
    atendimento_id INTEGER REFERENCES oraculo_atendimento(id) ON DELETE CASCADE,
    ligada         BOOLEAN NOT NULL,
    atualizado_em  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE UNIQUE INDEX uq_sugestao_pref_geral
    ON oraculo_sugestao_escrita_pref (tenant_id, user_id)
    WHERE atendimento_id IS NULL;
CREATE UNIQUE INDEX uq_sugestao_pref_conversa
    ON oraculo_sugestao_escrita_pref (tenant_id, user_id, atendimento_id)
    WHERE atendimento_id IS NOT NULL;
CREATE INDEX idx_sugestao_pref_atendimento
    ON oraculo_sugestao_escrita_pref (atendimento_id)
    WHERE atendimento_id IS NOT NULL;

ALTER TABLE oraculo_sugestao_escrita_pref ENABLE ROW LEVEL SECURITY;
ALTER TABLE oraculo_sugestao_escrita_pref FORCE  ROW LEVEL SECURITY;
CREATE POLICY oraculo_sugestao_escrita_pref_tenant_isolation
    ON oraculo_sugestao_escrita_pref
    FOR ALL
    USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);

INSERT INTO settings_manager_coresettings (key, value, description) VALUES
    ('SUGESTAO_ESCRITA_MODO', 'bloqueada',
     'Sugestão de escrita por IA no chat, padrão das empresas: bloqueada, desligada (cada atendente liga) ou ligada. Gera custo no provedor de IA; use só com chave de projeto com cobrança, porque a cota gratuita do provedor pode usar os textos para treino.'),
    ('SUGESTAO_ESCRITA_LLM_CLASS', '',
     'Provedor usado só na sugestão de escrita (ex.: ChatGoogleGenerativeAI). Vazio = o da empresa. Só vale com SUGESTAO_ESCRITA_MODEL preenchido.'),
    ('SUGESTAO_ESCRITA_MODEL', '',
     'Modelo usado só na sugestão de escrita. Vazio = o da empresa.'),
    ('SUGESTAO_ESCRITA_PAUSA_MS', '1000',
     'Tempo sem digitar, em milissegundos, até pedir a sugestão (500 a 5000).'),
    ('SUGESTAO_ESCRITA_MIN_CARACTERES', '15',
     'Tamanho mínimo do texto para pedir sugestão.'),
    ('SUGESTAO_ESCRITA_MAX_CARACTERES', '1000',
     'Tamanho máximo do texto para pedir sugestão (até 4000).'),
    ('SUGESTAO_ESCRITA_TETO_USUARIO_MINUTO', '12',
     'Pedidos à IA por atendente por minuto. 0 impede todos.'),
    ('SUGESTAO_ESCRITA_TETO_TENANT_HORA', '300',
     'Pedidos à IA por empresa por hora. 0 impede todos.'),
    ('SUGESTAO_ESCRITA_TETO_TENANT_DIA', '1000',
     'Pedidos à IA por empresa por dia. 0 impede todos.'),
    ('PROMPT_SUGESTAO_ESCRITA_SYSTEM', '',
     'Instrução de sistema da sugestão de escrita. Vazio = o texto padrão do ia_engine.')
ON CONFLICT (key) DO NOTHING;
