-- Resposta da pergunta "Deseja sincronizar os contatos do celular?" feita no
-- pareamento (plano 44, B2, decisão B-D11).
--
-- Uma vez por conexão: `NULL` = ainda não perguntado; `TRUE` = respondeu
-- "Sim" (a sincronização fica pendente até um lote desta conexão ser
-- aplicado); `FALSE` = "Agora não". A primeira resposta vale. Nada de
-- telefone aqui.
--
-- Conexões que já existem recebem `FALSE` no backfill, para não serem
-- perguntadas de repente; o botão "Sincronizar contatos" continua disponível
-- para elas. Nenhuma outra linha muda.

ALTER TABLE whatsapp_instance
    ADD COLUMN IF NOT EXISTS agenda_pareamento_resposta BOOLEAN NULL,
    ADD COLUMN IF NOT EXISTS agenda_pareamento_respondida_em TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS agenda_pareamento_respondida_por_id INT NULL
        REFERENCES auth_user(id) ON DELETE SET NULL;

UPDATE whatsapp_instance
   SET agenda_pareamento_resposta = FALSE
 WHERE agenda_pareamento_resposta IS NULL;

CREATE INDEX IF NOT EXISTS contato_importacao_tenant_instancia
    ON contato_importacao (tenant_id, instance_id) WHERE instance_id IS NOT NULL;
