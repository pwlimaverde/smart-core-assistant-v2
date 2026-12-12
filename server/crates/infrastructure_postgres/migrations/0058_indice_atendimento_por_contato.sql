-- Revisão do plano bot-por-contato-e-miniatura — índice dos atendimentos de
-- um contato.
--
-- A miniatura da lista de contatos (F4) procura, para cada linha, as conversas
-- do contato; a resolução do atendimento da mensagem faz o mesmo. Sem índice
-- por `contato_id`, cada busca varria os atendimentos do tenant.
CREATE INDEX IF NOT EXISTS oraculo_atendimento_tenant_contato
    ON oraculo_atendimento (tenant_id, contato_id);
