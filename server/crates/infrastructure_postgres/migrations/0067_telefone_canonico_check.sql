-- Trava do telefone canônico no banco (correção de 17/12/2026).
--
-- O dono viu na tela "Não atender" números com sufixo de aparelho
-- (`5588…:66`) e o mesmo contato repetido. Causa: contatos gravados antes da
-- F0 (12/12/2026) com o JID do participante, e a lista branca copiando o
-- telefone desses contatos. A regra canônica já existia em
-- `domain_whatsapp::telefone`, mas nada impedia um caminho de gravar fora dela.
--
-- CHECK `telefone_canonico` em `oraculo_contato.telefone` e
-- `whatsapp_whitelist.phone_number`, espelho de `telefone::validar`: só
-- dígitos, de 8 a 15 (E.164). Criado `NOT VALID`: vale para toda linha nova ou
-- alterada a partir de agora, sem falhar por alguma linha antiga que a limpeza
-- (0066) não soube corrigir. A 0068 valida a restrição.
--
-- Reversível:
--   ALTER TABLE oraculo_contato    DROP CONSTRAINT IF EXISTS oraculo_contato_telefone_canonico;
--   ALTER TABLE whatsapp_whitelist DROP CONSTRAINT IF EXISTS whatsapp_whitelist_telefone_canonico;

ALTER TABLE oraculo_contato
    ADD CONSTRAINT oraculo_contato_telefone_canonico
    CHECK (telefone IS NULL OR telefone ~ '^[0-9]{8,15}$') NOT VALID;

ALTER TABLE whatsapp_whitelist
    ADD CONSTRAINT whatsapp_whitelist_telefone_canonico
    CHECK (phone_number ~ '^[0-9]{8,15}$') NOT VALID;
