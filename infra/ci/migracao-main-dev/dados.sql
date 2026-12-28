-- Dados fictícios no esquema da `main`, antes das migrações da `dev`.
--
-- Traz os formatos que a produção pode ter e que as migrações transformam:
-- telefone com sufixo de aparelho ou máscara, contato duplicado, LID no lugar do
-- telefone, celular sem o nono dígito. Quando a `main` já recusa telefone fora
-- do formato (0067), as linhas sujas ficam de fora: não podem existir lá.
BEGIN;

CREATE SCHEMA conferencia;
CREATE TABLE conferencia.caso AS
SELECT to_regclass('public.telefone_limpeza_log') IS NULL AS com_sujeira;

INSERT INTO auth_user (username, email)
VALUES ('ficticio-a', 'a@exemplo.test'), ('ficticio-b', 'b@exemplo.test');
INSERT INTO tenants_tenant (name, slug, api_key, owner_id)
SELECT 'Empresa ' || u.username, u.username, 'chave-' || u.username, u.id
  FROM auth_user u WHERE u.username LIKE 'ficticio-%';
-- Só uma das duas tem linha de configuração.
INSERT INTO tenants_tenantconfig (tenant_id)
SELECT id FROM tenants_tenant WHERE slug = 'ficticio-a'
ON CONFLICT DO NOTHING;
INSERT INTO whatsapp_instance (tenant_id, name, provider)
SELECT id, 'conexao-' || slug, 'evolution' FROM tenants_tenant WHERE slug LIKE 'ficticio-%';

CREATE TABLE conferencia.contato (nome TEXT, slug TEXT, telefone TEXT, email TEXT, dias INT, sujo BOOLEAN);
INSERT INTO conferencia.contato VALUES
    ('Ana',       'ficticio-a', '5511900000001',    'ana@exemplo.test', 30, FALSE),
    ('Ana dupla', 'ficticio-a', '5511900000001:66', NULL,               20, TRUE),
    ('Beto',      'ficticio-a', '(11) 90000-0002',  'beto@exemplo.test', 10, TRUE),
    ('Caio',      'ficticio-a', '551190000003',     NULL,                9, FALSE),
    ('Dora',      'ficticio-a', '100000000000001',  '',                  8, FALSE),
    ('Eva',       'ficticio-b', '5511900000001',    'eva@exemplo.test',  7, FALSE);
DELETE FROM conferencia.contato
 WHERE sujo AND NOT (SELECT com_sujeira FROM conferencia.caso);

INSERT INTO oraculo_contato (tenant_id, telefone, nome_contato, email, data_cadastro)
SELECT t.id, c.telefone, c.nome, c.email, NOW() - c.dias * INTERVAL '1 day'
  FROM conferencia.contato c JOIN tenants_tenant t ON t.slug = c.slug;
INSERT INTO whatsapp_contact (tenant_id, contact_id, instance_id, jid)
SELECT c.tenant_id, c.id, i.id, c.telefone
  FROM oraculo_contato c JOIN whatsapp_instance i ON i.tenant_id = c.tenant_id;

-- Uma conversa por contato, com uma mensagem dele e outra do atendente.
INSERT INTO oraculo_atendimento (tenant_id, contato_id)
SELECT tenant_id, id FROM oraculo_contato;
INSERT INTO oraculo_mensagem (tenant_id, atendimento_id, conteudo, remetente)
SELECT a.tenant_id, a.id, 'mensagem fictícia', r.remetente
  FROM oraculo_atendimento a JOIN oraculo_contato c ON c.id = a.contato_id
 CROSS JOIN LATERAL (VALUES (c.telefone), ('atendente')) r(remetente);

-- As duas Anas na mesma empresa (o vínculo repetido some na união) e a primeira
-- em mais uma.
INSERT INTO oraculo_cliente (tenant_id, nome_fantasia)
SELECT id, n FROM tenants_tenant, (VALUES ('Cliente Um'), ('Cliente Dois')) v(n)
 WHERE slug LIKE 'ficticio-%';
INSERT INTO oraculo_cliente_contatos (tenant_id, cliente_id, contato_id)
SELECT c.tenant_id, cl.id, c.id
  FROM oraculo_contato c JOIN oraculo_cliente cl ON cl.tenant_id = c.tenant_id
 WHERE (c.nome_contato LIKE 'Ana%' AND cl.nome_fantasia = 'Cliente Um')
    OR (c.nome_contato = 'Ana' AND cl.nome_fantasia = 'Cliente Dois');

-- Com a 0072 já na `main`, quem marca a empresa principal é a aplicação.
DO $$ BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns
                WHERE table_schema = 'public' AND table_name = 'oraculo_cliente_contatos'
                  AND column_name = 'principal') THEN
        UPDATE oraculo_cliente_contatos v SET principal = TRUE
         WHERE v.id = (SELECT MIN(x.id) FROM oraculo_cliente_contatos x
                        WHERE x.contato_id = v.contato_id);
    END IF;
END $$;

-- Lista de ignorados sem contato ligado, com o celular na outra forma.
INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number)
SELECT id, 'Caio', '5511990000003' FROM tenants_tenant WHERE slug = 'ficticio-a';

-- Treinamento da IA e departamento.
INSERT INTO oraculo_departamento (tenant_id, nome)
SELECT id, 'Atendimento' FROM tenants_tenant WHERE slug LIKE 'ficticio-%';
INSERT INTO oraculo_treinamento (tenant_id, tag, grupo)
SELECT id, 'horario', 'geral' FROM tenants_tenant WHERE slug LIKE 'ficticio-%';
INSERT INTO oraculo_documento (tenant_id, treinamento_id)
SELECT tenant_id, id FROM oraculo_treinamento;

-- Quantas linhas cada tabela tem antes das migrações da `dev`, e quais são.
CREATE TABLE conferencia.antes (tabela TEXT PRIMARY KEY, chave TEXT, linhas BIGINT NOT NULL);
CREATE TABLE conferencia.linha (tabela TEXT, chave TEXT, PRIMARY KEY (tabela, chave));
DO $$
DECLARE t TEXT; k TEXT;
BEGIN
    FOR t IN SELECT tablename FROM pg_tables
              WHERE schemaname = 'public' AND tablename <> '_sqlx_migrations'
    LOOP
        -- Primeira coluna da chave primária que existir sozinha; sem ela, só a contagem.
        SELECT a.attname INTO k
          FROM pg_index i JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = i.indkey[0]
         WHERE i.indrelid = format('public.%I', t)::regclass AND i.indisprimary AND i.indnatts = 1;
        EXECUTE format('INSERT INTO conferencia.antes SELECT %L, %L, COUNT(*) FROM public.%I', t, k, t);
        IF k IS NOT NULL THEN
            EXECUTE format('INSERT INTO conferencia.linha SELECT %L, %I::text FROM public.%I', t, k, t);
        END IF;
    END LOOP;
END $$;

-- O conteúdo que nenhuma migração pode trocar.
CREATE TABLE conferencia.conteudo AS
SELECT 'mensagem' AS tipo, id, conteudo AS valor FROM oraculo_mensagem
UNION ALL SELECT 'nome do contato', id, nome_contato FROM oraculo_contato
UNION ALL SELECT 'e-mail do contato', id, email FROM oraculo_contato
UNION ALL SELECT 'nome do cliente', id, nome_fantasia FROM oraculo_cliente
UNION ALL SELECT 'situação da conversa', id, status FROM oraculo_atendimento;
COMMIT;

SELECT tabela, linhas FROM conferencia.antes WHERE linhas > 0 ORDER BY tabela;
