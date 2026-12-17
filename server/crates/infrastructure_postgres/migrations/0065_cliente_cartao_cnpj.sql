-- C2 (plano 44) — e-mail e retrato do cartão CNPJ no cliente.
--
-- - `email`: e-mail da empresa, editável (o cadastro não tinha onde guardá-lo).
-- - `cartao_cnpj`, `cartao_cnpj_em`, `cartao_cnpj_fonte`: o retrato somente
--   leitura dos dados públicos da empresa (sem QSA), gravado pelo SERVIDOR a
--   partir do cache da consulta de CNPJ — nunca do corpo enviado pelo app
--   (C-D10) —, com a data da consulta à fonte e o rótulo da fonte.
--
-- Colunas nullable, sem default: nenhuma linha é reescrita.
--
-- Reversível:
--   ALTER TABLE oraculo_cliente DROP COLUMN IF EXISTS email,
--       DROP COLUMN IF EXISTS cartao_cnpj, DROP COLUMN IF EXISTS cartao_cnpj_em,
--       DROP COLUMN IF EXISTS cartao_cnpj_fonte;
ALTER TABLE oraculo_cliente
    ADD COLUMN IF NOT EXISTS email             VARCHAR(254) NULL,
    ADD COLUMN IF NOT EXISTS cartao_cnpj       JSONB        NULL,
    ADD COLUMN IF NOT EXISTS cartao_cnpj_em    TIMESTAMPTZ  NULL,
    ADD COLUMN IF NOT EXISTS cartao_cnpj_fonte VARCHAR(30)  NULL;
