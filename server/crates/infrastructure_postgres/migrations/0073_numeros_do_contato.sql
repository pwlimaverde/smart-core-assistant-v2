-- Vários números por contato, e a conversa com o próprio número (plano 47, F3/M3).
--
-- 1. `oraculo_contato_telefone`: os números de cada contato, um deles principal.
--    `oraculo_contato.telefone` continua existindo como espelho do principal;
--    os dois lados são mantidos por gatilho, porque várias portas gravam a
--    coluna antiga (ingestão, cadastro, importação) e no gatilho nenhuma
--    escapa. O número é único por tenant, comparado por `telefone_chave`: a
--    regra do nono dígito passa a valer também no banco.
-- 2. `oraculo_atendimento.telefone_conversa`: por qual número a pessoa está
--    falando naquela conversa. É por ele que se responde. Trocar o número
--    principal do contato não muda a conversa que já existe.
-- 3. `conexao_da_conversa`: a conexão por onde AQUELE número escreveu.
--
-- `tipo`:
--   telefone   — número comum;
--   indefinido — 14 ou 15 dígitos: pode ser um LID gravado como telefone ou,
--                mais raro, número estrangeiro. Não é apagado nem convertido;
--   lid        — identificador do WhatsApp sem número (gravado pela F3c).
--
-- Só acréscimos. RLS + FORCE na tabela nova; os GRANTs vêm do
-- `ALTER DEFAULT PRIVILEGES` da 0018.

-- A conta da aplicação ignora a RLS: a chave composta garante, no banco, que o
-- número e o contato são da mesma empresa usuária.
CREATE UNIQUE INDEX oraculo_contato_tenant_id_id ON oraculo_contato (tenant_id, id);

CREATE TABLE oraculo_contato_telefone (
    id            SERIAL PRIMARY KEY,
    tenant_id     UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    contato_id    INT  NOT NULL,
    telefone      VARCHAR(20) NOT NULL CHECK (telefone ~ '^[0-9]{8,15}$'),
    tipo          VARCHAR(12) NOT NULL DEFAULT 'telefone'
                  CHECK (tipo IN ('telefone', 'lid', 'indefinido')),
    rotulo        VARCHAR(12) NOT NULL DEFAULT 'celular'
                  CHECK (rotulo IN ('celular', 'trabalho', 'casa', 'outro')),
    principal     BOOLEAN NOT NULL DEFAULT FALSE,
    nome_perfil   VARCHAR(100) NULL,
    origem        VARCHAR(20) NULL,
    -- O lote que acrescentou ESTE número (desfazer o lote tira só ele).
    importacao_id INT NULL REFERENCES contato_importacao(id) ON DELETE SET NULL,
    criado_por_id INT NULL REFERENCES auth_user(id) ON DELETE SET NULL,
    criado_em     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    excluido_em   TIMESTAMPTZ NULL,
    FOREIGN KEY (tenant_id, contato_id)
        REFERENCES oraculo_contato (tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE oraculo_contato_telefone ENABLE ROW LEVEL SECURITY;
ALTER TABLE oraculo_contato_telefone FORCE  ROW LEVEL SECURITY;
CREATE POLICY oraculo_contato_telefone_tenant_isolation ON oraculo_contato_telefone
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE UNIQUE INDEX oraculo_contato_telefone_chave_viva
    ON oraculo_contato_telefone (tenant_id, telefone_chave(telefone)) WHERE excluido_em IS NULL;
CREATE UNIQUE INDEX oraculo_contato_telefone_um_principal
    ON oraculo_contato_telefone (contato_id) WHERE principal AND excluido_em IS NULL;
CREATE INDEX oraculo_contato_telefone_tenant_contato
    ON oraculo_contato_telefone (tenant_id, contato_id);
CREATE INDEX oraculo_contato_telefone_importacao
    ON oraculo_contato_telefone (tenant_id, importacao_id) WHERE importacao_id IS NOT NULL;

-- Preenchimento: contatos vivos com telefone no formato aceito. Se dois
-- contatos vivos têm a mesma chave, o número fica com o mais antigo; o outro
-- continua como está (a F5 o mostra como possível duplicado).
INSERT INTO oraculo_contato_telefone
       (tenant_id, contato_id, telefone, tipo, principal, nome_perfil, origem, criado_em)
SELECT DISTINCT ON (tenant_id, telefone_chave(telefone))
       tenant_id, id, telefone,
       CASE WHEN length(telefone) >= 14 THEN 'indefinido' ELSE 'telefone' END,
       TRUE, nome_perfil_whatsapp, origem, data_cadastro
  FROM oraculo_contato
 WHERE excluido_em IS NULL
   AND telefone ~ '^[0-9]{8,15}$'
 ORDER BY tenant_id, telefone_chave(telefone), data_cadastro, id;

DO $$
DECLARE
    sem_numero BIGINT;
BEGIN
    SELECT COUNT(*) INTO sem_numero
      FROM oraculo_contato c
     WHERE c.excluido_em IS NULL
       AND c.telefone ~ '^[0-9]{8,15}$'
       AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone t WHERE t.contato_id = c.id);
    IF sem_numero > 0 THEN
        RAISE WARNING 'numeros_do_contato: % contato(s) com o número de outro contato vivo ficaram sem número próprio', sem_numero;
    END IF;
END
$$;

-- Coluna antiga → tabela. Só age quando a gravação veio direto no contato
-- (`pg_trigger_depth() = 1`): o espelhamento de volta não o dispara de novo.
CREATE OR REPLACE FUNCTION contato_telefone_da_coluna()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    novo    TEXT := COALESCE(NEW.telefone, '');
    especie TEXT := CASE WHEN length(COALESCE(NEW.telefone, '')) >= 14
                         THEN 'indefinido' ELSE 'telefone' END;
    achado  INT;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
    END IF;

    IF NEW.excluido_em IS NOT NULL THEN
        -- Excluir o contato libera os números dele: quem voltar a escrever
        -- vira contato novo.
        IF TG_OP = 'UPDATE' AND OLD.excluido_em IS NULL THEN
            UPDATE oraculo_contato_telefone SET excluido_em = NEW.excluido_em
             WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND excluido_em IS NULL;
        END IF;
        RETURN NULL;
    END IF;

    IF TG_OP = 'UPDATE' THEN
        IF OLD.excluido_em IS NOT NULL THEN
            -- O contato voltou (só ao desfazer uma junção): voltam os números
            -- que saíram com ele e que ninguém pegou nesse meio-tempo.
            UPDATE oraculo_contato_telefone t SET excluido_em = NULL
             WHERE t.tenant_id = NEW.tenant_id AND t.contato_id = NEW.id
               AND t.excluido_em = OLD.excluido_em
               AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone o
                                WHERE o.tenant_id = t.tenant_id AND o.excluido_em IS NULL
                                  AND telefone_chave(o.telefone) = telefone_chave(t.telefone));
            IF EXISTS (SELECT 1 FROM oraculo_contato_telefone o
                        WHERE o.tenant_id = NEW.tenant_id AND o.excluido_em IS NULL
                          AND telefone_chave(o.telefone) = telefone_chave(novo)) THEN
                -- Já é dele de novo, ou outro contato pegou nesse meio-tempo.
                PERFORM espelhar_telefone_do_contato(NEW.tenant_id, NEW.id);
                RETURN NULL;
            END IF;
        ELSIF NEW.telefone IS NOT DISTINCT FROM OLD.telefone THEN
            RETURN NULL;
        END IF;
    END IF;

    IF novo !~ '^[0-9]{8,15}$' THEN
        -- Telefone apagado: o principal deixa de valer. Nenhuma porta do
        -- sistema faz isso hoje; os demais números continuam no contato.
        UPDATE oraculo_contato_telefone SET excluido_em = NOW()
         WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id
           AND principal AND excluido_em IS NULL;
        RETURN NULL;
    END IF;

    SELECT id INTO achado FROM oraculo_contato_telefone
     WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id AND excluido_em IS NULL
       AND telefone_chave(telefone) = telefone_chave(novo);
    IF achado IS NOT NULL THEN
        -- Já é um dos números da pessoa: passa a ser o principal. O índice
        -- único parcial não é adiável, por isso o anterior sai antes.
        UPDATE oraculo_contato_telefone SET principal = FALSE
         WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id
           AND principal AND excluido_em IS NULL AND id <> achado;
        UPDATE oraculo_contato_telefone SET principal = TRUE, telefone = novo
         WHERE id = achado;
        RETURN NULL;
    END IF;

    UPDATE oraculo_contato_telefone
       SET telefone = novo, tipo = especie, nome_perfil = NULL
     WHERE tenant_id = NEW.tenant_id AND contato_id = NEW.id
       AND principal AND excluido_em IS NULL;
    IF NOT FOUND THEN
        INSERT INTO oraculo_contato_telefone
               (tenant_id, contato_id, telefone, tipo, principal, nome_perfil, origem)
        VALUES (NEW.tenant_id, NEW.id, novo, especie, TRUE,
                NEW.nome_perfil_whatsapp, NEW.origem);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER contato_telefone_da_coluna
    AFTER INSERT OR UPDATE OF telefone, excluido_em ON oraculo_contato
    FOR EACH ROW EXECUTE FUNCTION contato_telefone_da_coluna();

-- Tabela → coluna: o espelho é o principal. Sem principal, a coluna fica nula:
-- um número removido ou movido não pode continuar levando ao dono antigo.
CREATE OR REPLACE FUNCTION espelhar_telefone_do_contato(p_tenant uuid, p_contato int)
RETURNS void
LANGUAGE sql
AS $$
    UPDATE oraculo_contato c
       SET telefone = p.telefone
      FROM (SELECT (SELECT t.telefone FROM oraculo_contato_telefone t
                     WHERE t.tenant_id = p_tenant AND t.contato_id = p_contato
                       AND t.principal AND t.excluido_em IS NULL) AS telefone) p
     WHERE c.tenant_id = p_tenant AND c.id = p_contato
       AND c.excluido_em IS NULL AND c.telefone IS DISTINCT FROM p.telefone
$$;

CREATE OR REPLACE FUNCTION contato_telefone_para_coluna()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
    END IF;
    -- Número que mudou de contato: o antigo dono solta antes de o novo pegar
    -- (o telefone é único entre os contatos vivos).
    IF TG_OP = 'DELETE' THEN
        PERFORM espelhar_telefone_do_contato(OLD.tenant_id, OLD.contato_id);
        RETURN NULL;
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.contato_id <> OLD.contato_id THEN
        PERFORM espelhar_telefone_do_contato(OLD.tenant_id, OLD.contato_id);
    END IF;
    PERFORM espelhar_telefone_do_contato(NEW.tenant_id, NEW.contato_id);
    RETURN NULL;
END
$$;

CREATE TRIGGER contato_telefone_para_coluna
    AFTER INSERT OR UPDATE OR DELETE ON oraculo_contato_telefone
    FOR EACH ROW EXECUTE FUNCTION contato_telefone_para_coluna();

-- A conversa guarda o próprio número. Fora do formato aceito (grupo, texto
-- antigo) fica nulo, e quem lê usa o telefone do contato.
ALTER TABLE oraculo_atendimento ADD COLUMN telefone_conversa VARCHAR(20) NULL
    CHECK (telefone_conversa ~ '^[0-9]{8,15}$');
UPDATE oraculo_atendimento a
   SET telefone_conversa = c.telefone
  FROM oraculo_contato c
 WHERE c.id = a.contato_id AND c.tenant_id = a.tenant_id
   AND c.telefone ~ '^[0-9]{8,15}$';
-- O "digitando" recebido traz só o número, e chega a cada poucos segundos.
CREATE INDEX oraculo_atendimento_por_numero
    ON oraculo_atendimento (tenant_id, telefone_conversa);

-- Toda conversa nova nasce com número, por qualquer porta: quem não informa
-- recebe o principal do contato.
CREATE OR REPLACE FUNCTION atendimento_telefone_da_conversa()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.telefone_conversa IS NULL THEN
        SELECT c.telefone INTO NEW.telefone_conversa
          FROM oraculo_contato c
         WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.contato_id
           AND c.excluido_em IS NULL AND c.telefone ~ '^[0-9]{8,15}$';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER atendimento_telefone_da_conversa
    BEFORE INSERT ON oraculo_atendimento
    FOR EACH ROW EXECUTE FUNCTION atendimento_telefone_da_conversa();

-- A conexão por onde responder a uma conversa: a última em que AQUELE número
-- escreveu, se continuar ativa; senão, a regra por contato da 0050.
CREATE OR REPLACE FUNCTION conexao_da_conversa(p_tenant uuid, p_contato int, p_telefone text)
RETURNS int
LANGUAGE sql
STABLE
AS $$
    SELECT COALESCE(
        (SELECT wc.instance_id
           FROM whatsapp_contact wc
           JOIN whatsapp_instance wi
             ON wi.id = wc.instance_id AND wi.tenant_id = wc.tenant_id
          WHERE wc.tenant_id = p_tenant
            AND wc.jid IN (p_telefone, telefone_variante(p_telefone))
            AND wc.active
            AND wi.active
            AND wi.excluido_em IS NULL
          ORDER BY wc.updated_at DESC, wc.id DESC
          LIMIT 1),
        conexao_do_contato(p_tenant, p_contato))
$$;
