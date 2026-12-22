-- A empresa principal de cada contato (plano 47, F2/M2).
--
-- Um contato pode estar ligado a várias empresas; o cartão do quadro mostra
-- uma. Até aqui valia a de menor id, sem como trocar. A marca nasce nessa mesma
-- empresa, então nada muda na tela até alguém escolher outra.
--
-- Quem lê usa sempre a mesma ordem: a principal, se estiver viva; senão a de
-- menor id entre as vivas. Assim, excluir a empresa principal não deixa o
-- cartão vazio.

ALTER TABLE oraculo_cliente_contatos
    ADD COLUMN IF NOT EXISTS principal BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS criado_em TIMESTAMPTZ NULL;

UPDATE oraculo_cliente_contatos v
   SET principal = TRUE
  FROM (SELECT DISTINCT ON (cc.contato_id) cc.id
          FROM oraculo_cliente_contatos cc
          JOIN oraculo_cliente cl
            ON cl.id = cc.cliente_id AND cl.tenant_id = cc.tenant_id
         WHERE cl.excluido_em IS NULL
         ORDER BY cc.contato_id, cc.cliente_id) primeira
 WHERE v.id = primeira.id;

CREATE UNIQUE INDEX oraculo_cliente_contatos_um_principal
    ON oraculo_cliente_contatos (contato_id) WHERE principal;
-- O UNIQUE da tabela começa pelo cliente; o cartão e a lista entram pelo contato.
CREATE INDEX oraculo_cliente_contatos_por_contato
    ON oraculo_cliente_contatos (tenant_id, contato_id);
