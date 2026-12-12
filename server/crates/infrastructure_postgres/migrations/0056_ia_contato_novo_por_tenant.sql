-- F2 do plano bot-por-contato-e-miniatura (decisão 13) — padrão da IA para o
-- contato NOVO, configurável por tenant.
--
-- Fábrica desligada (DEFAULT FALSE): a IA só responde a quem o operador liberou.
-- Os tenants que já existem recebem TRUE, preservando o comportamento de hoje
-- (todo contato novo era respondido); quem quiser o padrão novo muda com um
-- clique. Tenant criado depois desta migration nasce com FALSE.
--
-- O padrão vale só para o contato que ainda vai ser criado: mudar o padrão não
-- altera nenhum contato existente (ver `oraculo_contato.ia_ativa`, 0055).
ALTER TABLE tenants_tenantconfig
    ADD COLUMN IF NOT EXISTS ia_contato_novo BOOLEAN NOT NULL DEFAULT FALSE;

UPDATE tenants_tenantconfig SET ia_contato_novo = TRUE;

-- Tenant existente sem linha de configuração leria FALSE (o `COALESCE` de quem
-- cria o contato trata a ausência como fábrica). Ele também é "existente", e
-- preserva o comportamento de hoje: ganha a linha com o padrão ligado. As
-- demais colunas ficam no DEFAULT da tabela, como em qualquer linha criada
-- pelo `INSERT ... ON CONFLICT DO NOTHING` da configuração avançada.
INSERT INTO tenants_tenantconfig (tenant_id, ia_contato_novo)
SELECT t.id, TRUE
  FROM tenants_tenant t
 WHERE NOT EXISTS (
       SELECT 1 FROM tenants_tenantconfig c WHERE c.tenant_id = t.id
 );

COMMENT ON COLUMN tenants_tenantconfig.ia_contato_novo IS
    'IA ligada no contato novo? Padrão de fábrica FALSE; não altera contatos existentes';
