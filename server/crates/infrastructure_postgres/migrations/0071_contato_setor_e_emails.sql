-- Setor e vários e-mails do contato, e as funções da busca (plano 47, F1/M1).
--
-- 1. `oraculo_contato.setor`: o departamento da pessoa DENTRO da empresa dela.
--    Chama-se "setor" porque "departamento" já é o nome das equipes de
--    atendimento do sistema.
-- 2. `oraculo_contato_email`: vários e-mails por contato, um deles principal.
--    `oraculo_contato.email` continua existindo como espelho do principal, e os
--    dois lados são mantidos por gatilho: há várias portas que gravam a coluna
--    antiga (edição, importação, IA), e no gatilho nenhuma escapa.
--    O e-mail NÃO é único por tenant: o geral da empresa é de várias pessoas.
-- 3. `texto_de_busca` e `telefone_casa_busca`: a busca da tela sem depender de
--    acento, caixa, máscara do telefone nem nono dígito. `translate` no lugar
--    de `unaccent`, que não está instalada no banco.
--
-- Só acréscimos. RLS + FORCE na tabela nova; os GRANTs vêm do
-- `ALTER DEFAULT PRIVILEGES` da 0018.

ALTER TABLE oraculo_contato ADD COLUMN IF NOT EXISTS setor VARCHAR(100) NULL;

CREATE TABLE oraculo_contato_email (
    id         SERIAL PRIMARY KEY,
    tenant_id  UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    contato_id INT  NOT NULL REFERENCES oraculo_contato(id) ON DELETE CASCADE,
    email      VARCHAR(254) NOT NULL CHECK (btrim(email) <> ''),
    rotulo     VARCHAR(12) NOT NULL DEFAULT 'trabalho'
               CHECK (rotulo IN ('trabalho', 'pessoal', 'outro')),
    principal  BOOLEAN NOT NULL DEFAULT FALSE,
    -- Preenchido pela IA a partir da conversa (a ficha mostra a marca).
    pela_ia    BOOLEAN NOT NULL DEFAULT FALSE,
    criado_em  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE oraculo_contato_email ENABLE ROW LEVEL SECURITY;
ALTER TABLE oraculo_contato_email FORCE  ROW LEVEL SECURITY;
CREATE POLICY oraculo_contato_email_tenant_isolation ON oraculo_contato_email
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE UNIQUE INDEX oraculo_contato_email_sem_repetir
    ON oraculo_contato_email (contato_id, lower(email));
CREATE UNIQUE INDEX oraculo_contato_email_um_principal
    ON oraculo_contato_email (contato_id) WHERE principal;
CREATE INDEX oraculo_contato_email_tenant_contato
    ON oraculo_contato_email (tenant_id, contato_id);

-- O e-mail que cada contato já tem vira o principal dele (excluídos também: a
-- linha segue para a auditoria e a cópia é a mesma).
INSERT INTO oraculo_contato_email (tenant_id, contato_id, email, principal, pela_ia, criado_em)
SELECT tenant_id, id, btrim(email), TRUE, 'email' = ANY(campos_pela_ia), data_cadastro
  FROM oraculo_contato
 WHERE btrim(COALESCE(email, '')) <> '';

-- Coluna antiga → tabela. Só age quando a gravação veio direto na coluna
-- (`pg_trigger_depth() = 1`): o espelhamento de volta não o dispara de novo.
CREATE OR REPLACE FUNCTION contato_email_da_coluna()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    novo   TEXT := btrim(COALESCE(NEW.email, ''));
    ia     BOOLEAN := 'email' = ANY(NEW.campos_pela_ia);
    achado INT;
    resta  TEXT;
    resta_ia BOOLEAN;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'UPDATE' AND novo = btrim(COALESCE(OLD.email, '')) THEN
        RETURN NULL;
    END IF;

    IF novo = '' THEN
        IF TG_OP = 'INSERT' THEN
            RETURN NULL;
        END IF;
        -- Apagar o e-mail pela coluna apaga o principal; o mais antigo dos
        -- outros assume o lugar e volta para a coluna.
        DELETE FROM oraculo_contato_email
         WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND principal;
        UPDATE oraculo_contato_email SET principal = TRUE
         WHERE id = (SELECT id FROM oraculo_contato_email
                      WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id
                      ORDER BY id LIMIT 1)
        RETURNING email, pela_ia INTO resta, resta_ia;
        IF resta IS NOT NULL THEN
            UPDATE oraculo_contato
               SET email = resta,
                   campos_pela_ia = CASE WHEN resta_ia
                        THEN array_append(array_remove(campos_pela_ia, 'email'), 'email')
                        ELSE array_remove(campos_pela_ia, 'email') END
             WHERE tenant_id = NEW.tenant_id AND id = NEW.id;
        END IF;
        RETURN NULL;
    END IF;

    SELECT id INTO achado FROM oraculo_contato_email
     WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND lower(email) = lower(novo);
    IF achado IS NOT NULL THEN
        -- Já é um dos e-mails da pessoa: passa a ser o principal. O índice
        -- único parcial não é adiável, por isso o anterior sai antes.
        UPDATE oraculo_contato_email SET principal = FALSE
         WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND principal AND id <> achado;
        UPDATE oraculo_contato_email SET principal = TRUE, email = novo, pela_ia = ia
         WHERE id = achado;
        RETURN NULL;
    END IF;

    UPDATE oraculo_contato_email SET email = novo, pela_ia = ia
     WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND principal;
    IF NOT FOUND THEN
        INSERT INTO oraculo_contato_email (tenant_id, contato_id, email, principal, pela_ia)
        VALUES (NEW.tenant_id, NEW.id, novo, TRUE, ia);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER contato_email_da_coluna
    AFTER INSERT OR UPDATE OF email ON oraculo_contato
    FOR EACH ROW EXECUTE FUNCTION contato_email_da_coluna();

-- Tabela → coluna: o espelho é o principal, e a marca `email` de
-- `campos_pela_ia` acompanha a do principal.
CREATE OR REPLACE FUNCTION contato_email_para_coluna()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    alvo_tenant  UUID := COALESCE(NEW.tenant_id, OLD.tenant_id);
    alvo_contato INT  := COALESCE(NEW.contato_id, OLD.contato_id);
    atual        TEXT;
    ia           BOOLEAN;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
    END IF;
    SELECT email, pela_ia INTO atual, ia FROM oraculo_contato_email
     WHERE tenant_id = alvo_tenant AND contato_id = alvo_contato AND principal;
    UPDATE oraculo_contato
       SET email = atual,
           campos_pela_ia = CASE WHEN COALESCE(ia, FALSE)
                THEN array_append(array_remove(campos_pela_ia, 'email'), 'email')
                ELSE array_remove(campos_pela_ia, 'email') END
     WHERE tenant_id = alvo_tenant AND id = alvo_contato
       AND (COALESCE(email, '') <> COALESCE(atual, '')
            OR ('email' = ANY(campos_pela_ia)) <> COALESCE(ia, FALSE));
    RETURN NULL;
END
$$;

CREATE TRIGGER contato_email_para_coluna
    AFTER INSERT OR UPDATE OR DELETE ON oraculo_contato_email
    FOR EACH ROW EXECUTE FUNCTION contato_email_para_coluna();

-- Minúsculas e sem acento: a forma de comparar o texto digitado na busca.
CREATE OR REPLACE FUNCTION texto_de_busca(t text)
RETURNS text
LANGUAGE sql
IMMUTABLE
PARALLEL SAFE
AS $$
    SELECT lower(translate(COALESCE(t, ''),
        'áàâãäåéèêëíìîïóòôõöúùûüçñÁÀÂÃÄÅÉÈÊËÍÌÎÏÓÒÔÕÖÚÙÛÜÇÑ',
        'aaaaaaeeeeiiiiooooouuuucnAAAAAAEEEEIIIIOOOOOUUUUCN'))
$$;

-- O telefone gravado casa com o que foi digitado? Só quando o texto parece
-- telefone (dígitos e máscara). Casa por trecho, como sempre foi, e também
-- pelo número inteiro com ou sem DDI e com ou sem o nono dígito.
CREATE OR REPLACE FUNCTION telefone_casa_busca(telefone text, busca text)
RETURNS boolean
LANGUAGE sql
IMMUTABLE
PARALLEL SAFE
AS $$
    SELECT CASE
        WHEN telefone IS NULL OR busca !~ '^[0-9 ()+.\-]+$' OR busca !~ '[0-9]' THEN FALSE
        ELSE (
            SELECT strpos(telefone, d) > 0
                OR (length(d) = 9 AND left(d, 1) = '9'
                    AND right(telefone, 8) = right(d, 8))
                OR (length(d) IN (10, 11)
                    AND telefone_chave(telefone) = telefone_chave('55' || d))
                OR (length(d) >= 12
                    AND telefone_chave(telefone) = telefone_chave(d))
              FROM (SELECT regexp_replace(busca, '[^0-9]', '', 'g') AS d) x)
    END
$$;
