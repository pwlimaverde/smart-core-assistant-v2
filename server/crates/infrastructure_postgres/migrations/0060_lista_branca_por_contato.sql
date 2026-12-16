-- Lista branca a partir do contato (plano 44, A1).
--
-- A "lista branca" é a `whatsapp_whitelist` que já existe (tela "Números
-- ignorados"): o número que está nela é descartado na entrada. A tela de
-- contatos passa a mostrar e alterar essa lista pelo contato, e para isso a
-- entrada precisa saber de qual contato é (`contact_id`).
--
-- 1. `telefone_variante(t)`: a outra forma do mesmo celular brasileiro (com
--    ou sem o nono dígito), espelho de `domain_whatsapp::telefone::variantes`
--    (o teste de integração confere as duas). `NULL` quando não há outra
--    forma (fixo, número estrangeiro, texto).
-- 2. Backfill de `contact_id`, só onde está `NULL` e só quando há UM contato
--    não excluído do mesmo tenant com o telefone igual ou na variante. Com
--    dois ou mais (duplicata), fica `NULL`: o selo da tela casa pelo telefone.
-- 3. Índice para o selo e o lote de IA (`contact_id` das entradas valendo).
--
-- Nenhuma entrada muda de estado (`active` e `excluido_em` intactos).
-- Para desfazer o backfill não há o que guardar: `contact_id` era `NULL`.

CREATE OR REPLACE FUNCTION telefone_variante(t text)
RETURNS text
LANGUAGE sql
IMMUTABLE
PARALLEL SAFE
AS $$
    SELECT CASE
        -- 55 + DDD + 9 + celular (13 dígitos): a forma sem o nono dígito.
        WHEN t ~ '^55[1-9]{2}9[6-9][0-9]{7}$' THEN substr(t, 1, 4) || substr(t, 6)
        -- 55 + DDD + celular de 8 dígitos (12): a forma com o nono dígito.
        WHEN t ~ '^55[1-9]{2}[6-9][0-9]{7}$' THEN substr(t, 1, 4) || '9' || substr(t, 5)
    END
$$;

UPDATE whatsapp_whitelist w
   SET contact_id = m.contato_id
  FROM (
        SELECT e.id AS entrada_id, MIN(c.id) AS contato_id
          FROM whatsapp_whitelist e
          JOIN oraculo_contato c
            ON c.tenant_id = e.tenant_id
           AND c.excluido_em IS NULL
           AND (c.telefone = e.phone_number
                OR c.telefone = telefone_variante(e.phone_number))
         WHERE e.contact_id IS NULL
         GROUP BY e.id
        HAVING COUNT(DISTINCT c.id) = 1
       ) m
 WHERE w.id = m.entrada_id
   AND w.contact_id IS NULL;

CREATE INDEX IF NOT EXISTS whatsapp_whitelist_tenant_contato_ativo
    ON whatsapp_whitelist (tenant_id, contact_id)
 WHERE active AND excluido_em IS NULL;
