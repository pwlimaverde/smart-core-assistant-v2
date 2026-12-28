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

-- Lista de ignorados sem contato ligado, com o celular na outra forma.
INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number)
SELECT id, 'Caio', '5511990000003' FROM tenants_tenant WHERE slug = 'ficticio-a';

-- Quantas linhas cada tabela tem antes das migrações da `dev`.
CREATE TABLE conferencia.antes (tabela TEXT PRIMARY KEY, linhas BIGINT NOT NULL);
DO $$
DECLARE t TEXT;
BEGIN
    FOR t IN SELECT tablename FROM pg_tables
              WHERE schemaname = 'public' AND tablename <> '_sqlx_migrations'
    LOOP
        EXECUTE format('INSERT INTO conferencia.antes SELECT %L, COUNT(*) FROM public.%I', t, t);
    END LOOP;
END $$;
COMMIT;

SELECT tabela, linhas FROM conferencia.antes WHERE linhas > 0 ORDER BY tabela;
