-- Juntar dois contatos da mesma pessoa, e desfazer (plano 47, F5/M4).
--
-- 1. `contato_uniao`: quem ficou, quem saiu e as escolhas (nome do campo e lado,
--    nunca o valor).
-- 2. `contato_uniao_item`: cada linha que mudou, com o antes e o depois. É o que
--    permite desfazer. Os dois são apagados depois de 30 dias, ou na hora em que
--    o contato principal é excluído: a ficha tem dado pessoal.
-- 3. `contato_par`: duplas sugeridas por outra fonte (importação, WhatsApp) e
--    duplas que alguém disse não serem a mesma pessoa.
-- 4. Os gatilhos de espelho (0071 e 0073) ganham uma chave por transação: a
--    junção move linhas entre contatos e grava os dois lados ela mesma. Com o
--    gatilho agindo no meio, o desfazer não devolveria o estado de antes.
--
-- Só acréscimos. RLS + FORCE nas tabelas novas; os GRANTs vêm do
-- `ALTER DEFAULT PRIVILEGES` da 0018. As chaves compostas garantem, no banco,
-- que os dois contatos são da mesma empresa usuária.

CREATE TABLE contato_uniao (
    id              SERIAL PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    principal_id    INT NOT NULL,
    unido_id        INT NOT NULL,
    escolhas        JSONB NOT NULL DEFAULT '{}'::jsonb,
    conversas       INT NOT NULL DEFAULT 0,
    criado_por_id   INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    criado_em       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    desfeita_em     TIMESTAMPTZ NULL,
    desfeita_por_id INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    CHECK (principal_id <> unido_id),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, principal_id)
        REFERENCES oraculo_contato (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, unido_id)
        REFERENCES oraculo_contato (tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE contato_uniao ENABLE ROW LEVEL SECURITY;
ALTER TABLE contato_uniao FORCE  ROW LEVEL SECURITY;
CREATE POLICY contato_uniao_tenant_isolation ON contato_uniao
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE INDEX contato_uniao_tenant_data ON contato_uniao (tenant_id, criado_em DESC);
CREATE INDEX contato_uniao_principal ON contato_uniao (tenant_id, principal_id);
-- Um contato só pode ter saído em uma junção que ainda vale.
CREATE UNIQUE INDEX contato_uniao_unido_uma_vez
    ON contato_uniao (tenant_id, unido_id) WHERE desfeita_em IS NULL;

CREATE TABLE contato_uniao_item (
    id        BIGSERIAL PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    uniao_id  INT NOT NULL,
    tabela    VARCHAR(40) NOT NULL,
    linha_id  INT NOT NULL,
    acao      VARCHAR(12) NOT NULL CHECK (acao IN ('ficha', 'movido', 'marcado')),
    antes     JSONB NULL,
    depois    JSONB NULL,
    FOREIGN KEY (tenant_id, uniao_id)
        REFERENCES contato_uniao (tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE contato_uniao_item ENABLE ROW LEVEL SECURITY;
ALTER TABLE contato_uniao_item FORCE  ROW LEVEL SECURITY;
CREATE POLICY contato_uniao_item_tenant_isolation ON contato_uniao_item
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE INDEX contato_uniao_item_uniao ON contato_uniao_item (tenant_id, uniao_id);

CREATE TABLE contato_par (
    id               SERIAL PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    contato_menor_id INT NOT NULL,
    contato_maior_id INT NOT NULL,
    situacao         VARCHAR(12) NOT NULL CHECK (situacao IN ('sugerido', 'distintos')),
    origem           VARCHAR(20) NOT NULL
                     CHECK (origem IN ('importacao', 'whatsapp', 'pessoa', 'desfazer')),
    criado_por_id    INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    criado_em        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (contato_menor_id < contato_maior_id),
    UNIQUE (tenant_id, contato_menor_id, contato_maior_id),
    FOREIGN KEY (tenant_id, contato_menor_id)
        REFERENCES oraculo_contato (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, contato_maior_id)
        REFERENCES oraculo_contato (tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE contato_par ENABLE ROW LEVEL SECURITY;
ALTER TABLE contato_par FORCE  ROW LEVEL SECURITY;
CREATE POLICY contato_par_tenant_isolation ON contato_par
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);

-- Os mesmos gatilhos, que param quando a transação liga `app.sem_espelho`.
DROP TRIGGER contato_email_da_coluna ON oraculo_contato;
CREATE TRIGGER contato_email_da_coluna
    AFTER INSERT OR UPDATE OF email ON oraculo_contato
    FOR EACH ROW WHEN (current_setting('app.sem_espelho', true) IS DISTINCT FROM 'on')
    EXECUTE FUNCTION contato_email_da_coluna();

DROP TRIGGER contato_email_para_coluna ON oraculo_contato_email;
CREATE TRIGGER contato_email_para_coluna
    AFTER INSERT OR UPDATE OR DELETE ON oraculo_contato_email
    FOR EACH ROW WHEN (current_setting('app.sem_espelho', true) IS DISTINCT FROM 'on')
    EXECUTE FUNCTION contato_email_para_coluna();

DROP TRIGGER contato_telefone_da_coluna ON oraculo_contato;
CREATE TRIGGER contato_telefone_da_coluna
    AFTER INSERT OR UPDATE OF telefone, excluido_em ON oraculo_contato
    FOR EACH ROW WHEN (current_setting('app.sem_espelho', true) IS DISTINCT FROM 'on')
    EXECUTE FUNCTION contato_telefone_da_coluna();

DROP TRIGGER contato_telefone_para_coluna ON oraculo_contato_telefone;
CREATE TRIGGER contato_telefone_para_coluna
    AFTER INSERT OR UPDATE OR DELETE ON oraculo_contato_telefone
    FOR EACH ROW WHEN (current_setting('app.sem_espelho', true) IS DISTINCT FROM 'on')
    EXECUTE FUNCTION contato_telefone_para_coluna();
