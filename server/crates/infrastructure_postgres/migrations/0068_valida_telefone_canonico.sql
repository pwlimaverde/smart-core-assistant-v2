-- Valida a trava do telefone canônico depois da limpeza (0066).
--
-- A restrição da 0067 nasceu `NOT VALID` (vale só para linhas novas ou
-- alteradas). Com a limpeza feita, ela é validada aqui e passa a garantir
-- também as linhas antigas.
--
-- Defesa para a produção: se sobrou alguma linha que a limpeza não soube
-- corrigir (grupo, LID com `@lid`, texto), a validação NÃO é feita — o deploy
-- não pode cair por isso, e a restrição continua valendo para tudo que for
-- gravado ou alterado. Um aviso sai no log do Postgres com as contagens (sem
-- os valores), e basta rodar o `VALIDATE` à mão depois de corrigir as linhas.
--
-- Reversível: a validação não muda dado; para desfazer a trava, ver a 0067.
DO $$
DECLARE
    contatos_fora INT;
    lista_fora    INT;
BEGIN
    SELECT COUNT(*) INTO contatos_fora
      FROM oraculo_contato
     WHERE telefone IS NOT NULL AND telefone !~ '^[0-9]{8,15}$';
    SELECT COUNT(*) INTO lista_fora
      FROM whatsapp_whitelist
     WHERE phone_number !~ '^[0-9]{8,15}$';

    IF contatos_fora = 0 THEN
        ALTER TABLE oraculo_contato VALIDATE CONSTRAINT oraculo_contato_telefone_canonico;
    ELSE
        RAISE WARNING 'telefone_canonico: % contato(s) fora do formato; restrição não validada',
            contatos_fora;
    END IF;

    IF lista_fora = 0 THEN
        ALTER TABLE whatsapp_whitelist VALIDATE CONSTRAINT whatsapp_whitelist_telefone_canonico;
    ELSE
        RAISE WARNING 'telefone_canonico: % entrada(s) da lista branca fora do formato; restrição não validada',
            lista_fora;
    END IF;
END
$$;
