-- ============================================================
-- Reanálise da mídia que ficou sem descrição: a IA falhou (sem crédito, chave
-- recusada, fora do ar) e a mensagem seguiu só com o anexo.
-- Só acréscimos; a tabela já tem RLS.
-- ============================================================

ALTER TABLE oraculo_mensagem
    ADD COLUMN midia_analise_estado VARCHAR(20)
        CONSTRAINT oraculo_mensagem_midia_analise_estado_ck
        CHECK (midia_analise_estado IN ('pendente', 'reanalisada', 'falhou')),
    ADD COLUMN midia_analise_tentativas SMALLINT NOT NULL DEFAULT 0,
    ADD COLUMN midia_analise_proxima_em TIMESTAMPTZ,
    ADD COLUMN midia_analise_motivo VARCHAR(40);

COMMENT ON COLUMN oraculo_mensagem.midia_analise_estado IS
    'Reanálise pelo scheduler. NULL = nunca entrou; falhou = definitivo, não tenta mais.';
COMMENT ON COLUMN oraculo_mensagem.midia_analise_tentativas IS
    'Tentativas da reanálise que contaram (falta de crédito não conta).';
COMMENT ON COLUMN oraculo_mensagem.midia_analise_proxima_em IS
    'A partir de quando o scheduler pode tentar. Também é a reserva de quem está tentando.';
COMMENT ON COLUMN oraculo_mensagem.midia_analise_motivo IS
    'Código curto da última falha; nunca o texto do provedor.';

-- A fila: poucas linhas, porque a análise normal dá certo quase sempre. A
-- consulta repete estas condições para o planejador usar o índice.
CREATE INDEX oraculo_mensagem_midia_sem_analise
    ON oraculo_mensagem ("timestamp")
    WHERE arquivo_midia IS NOT NULL
      AND midia_purgada_em IS NULL
      AND COALESCE(analise_midia, '') = ''
      AND tipo IN ('audio', 'imagem', 'video')
      AND remetente NOT IN ('atendente', 'bot')
      AND midia_analise_estado IS DISTINCT FROM 'falhou';
