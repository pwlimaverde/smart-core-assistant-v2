-- F2 do plano bot-por-contato-e-miniatura — IA ligada ou desligada por contato.
--
-- Duas etapas na mesma migration, de propósito:
--  1. a coluna nasce com DEFAULT TRUE: todo contato que JÁ existe fica com a IA
--     ligada, que é o comportamento de hoje — nenhum contato muda de estado;
--  2. em seguida o DEFAULT vira FALSE: é o padrão de fábrica para a linha que
--     nenhum caminho de código decidir. Os dois caminhos que criam contato
--     (`salvar`, na primeira mensagem, e `criar_manual`) gravam o valor do
--     padrão do tenant (`tenants_tenantconfig.ia_contato_novo`, migration 0056).
--
-- A barreira do worker lê esta coluna a cada mensagem, entre a da instância e a
-- da conversa: contato com `ia_ativa = FALSE` não recebe resposta automática em
-- nenhuma conversa e em nenhuma conexão do tenant.
ALTER TABLE oraculo_contato
    ADD COLUMN IF NOT EXISTS ia_ativa BOOLEAN NOT NULL DEFAULT TRUE;

ALTER TABLE oraculo_contato
    ALTER COLUMN ia_ativa SET DEFAULT FALSE;

COMMENT ON COLUMN oraculo_contato.ia_ativa IS
    'IA responde a este contato? FALSE cala a resposta automática em todas as conversas';
