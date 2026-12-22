-- ============================================================
-- Encaminhamento de mídia: envio agendado no outbox e vínculo da
-- mensagem encaminhada com o lote e com a mensagem de origem.
-- Só acréscimos; as duas tabelas já têm RLS.
-- ============================================================

ALTER TABLE outbox ADD COLUMN disponivel_em TIMESTAMPTZ;

COMMENT ON COLUMN outbox.disponivel_em IS
    'Hora a partir da qual o relay pode publicar o evento. NULL = publicar já.';

CREATE INDEX idx_outbox_agendados
    ON outbox (disponivel_em)
    WHERE published_at IS NULL AND disponivel_em IS NOT NULL;

CREATE INDEX idx_outbox_ultimo_agendado
    ON outbox (tenant_id, disponivel_em DESC)
    WHERE disponivel_em IS NOT NULL;

ALTER TABLE oraculo_mensagem
    ADD COLUMN encaminhamento_id UUID,
    ADD COLUMN encaminhada_de_id INTEGER REFERENCES oraculo_mensagem(id) ON DELETE SET NULL;

COMMENT ON COLUMN oraculo_mensagem.encaminhamento_id IS
    'Lote do encaminhamento (action_id do pedido). NULL = mensagem que não foi encaminhada.';
COMMENT ON COLUMN oraculo_mensagem.encaminhada_de_id IS
    'Mensagem de origem da mídia encaminhada; vira NULL se a origem for apagada.';

CREATE INDEX idx_mensagem_encaminhamento
    ON oraculo_mensagem (tenant_id, timestamp)
    WHERE encaminhamento_id IS NOT NULL;

CREATE INDEX idx_mensagem_encaminhada_de
    ON oraculo_mensagem (encaminhada_de_id)
    WHERE encaminhada_de_id IS NOT NULL;
