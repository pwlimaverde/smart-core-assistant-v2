-- Origem do contato, lote de importação e histórico de nome (plano 44, D1).
--
-- A importação de arquivo (`.vcf`/`.csv`) e, depois, a sincronização da agenda
-- do WhatsApp criam contatos em lote e atualizam nomes. Para que isso seja
-- rastreável e reversível:
--
-- 1. `contato_importacao`: um lote aplicado (origem, gatilho, contagens, hash do
--    arquivo — que não identifica ninguém). O arquivo bruto NÃO é guardado.
-- 2. `oraculo_contato.origem` e `importacao_id`: de onde o contato veio e qual
--    lote o criou. `NULL` = legado. O default `mensagem` vale só para linhas
--    novas (`SET DEFAULT` não reescreve as existentes): é o caminho de quem
--    escreve ao tenant; o cadastro manual e a importação gravam a própria.
--    Só o contato CRIADO pelo lote recebe `importacao_id` (o renomeado não),
--    e é ele que o "Desfazer" pode apagar.
-- 3. `contato_nome_historico`: o nome anterior de cada troca (importação ou
--    edição manual), com origem e lote. Segue o contato (`ON DELETE CASCADE`).
--
-- Colunas novas são nullable e sem default que reescreva linhas. RLS + FORCE
-- nas tabelas novas; os GRANTs vêm do `ALTER DEFAULT PRIVILEGES` da 0018.

CREATE TABLE contato_importacao (
    id               SERIAL PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    -- agenda_whatsapp | arquivo
    origem           VARCHAR(20) NOT NULL,
    -- pareamento | botao | arquivo
    gatilho          VARCHAR(20) NOT NULL,
    instance_id      INT NULL REFERENCES whatsapp_instance(id) ON DELETE SET NULL,
    -- vcf | csv (só arquivo)
    formato          VARCHAR(10) NULL,
    conteudo_sha256  CHAR(64) NULL,
    criado_por_id    INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    criado_em        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    contagens        JSONB NOT NULL DEFAULT '{}',
    ia_ativa         BOOLEAN NOT NULL DEFAULT FALSE,
    desfeita_em      TIMESTAMPTZ NULL,
    desfeita_por_id  INT NULL REFERENCES auth_user(id) ON DELETE SET NULL
);
ALTER TABLE contato_importacao ENABLE ROW LEVEL SECURITY;
ALTER TABLE contato_importacao FORCE  ROW LEVEL SECURITY;
CREATE POLICY contato_importacao_tenant_isolation ON contato_importacao
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE INDEX contato_importacao_tenant_criado ON contato_importacao (tenant_id, criado_em DESC);

ALTER TABLE oraculo_contato
    ADD COLUMN IF NOT EXISTS origem VARCHAR(20) NULL,
    ADD COLUMN IF NOT EXISTS importacao_id INT NULL
        REFERENCES contato_importacao(id) ON DELETE SET NULL;
ALTER TABLE oraculo_contato ALTER COLUMN origem SET DEFAULT 'mensagem';
CREATE INDEX IF NOT EXISTS oraculo_contato_tenant_importacao
    ON oraculo_contato (tenant_id, importacao_id) WHERE importacao_id IS NOT NULL;

CREATE TABLE contato_nome_historico (
    id               SERIAL PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    contato_id       INT NOT NULL REFERENCES oraculo_contato(id) ON DELETE CASCADE,
    nome_anterior    VARCHAR(100) NULL,
    nome_novo        VARCHAR(100) NULL,
    -- manual | agenda_whatsapp | arquivo
    origem           VARCHAR(20) NOT NULL,
    importacao_id    INT NULL REFERENCES contato_importacao(id) ON DELETE SET NULL,
    alterado_por_id  INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    alterado_em      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE contato_nome_historico ENABLE ROW LEVEL SECURITY;
ALTER TABLE contato_nome_historico FORCE  ROW LEVEL SECURITY;
CREATE POLICY contato_nome_historico_tenant_isolation ON contato_nome_historico
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE INDEX contato_nome_historico_tenant_contato
    ON contato_nome_historico (tenant_id, contato_id, alterado_em DESC);
