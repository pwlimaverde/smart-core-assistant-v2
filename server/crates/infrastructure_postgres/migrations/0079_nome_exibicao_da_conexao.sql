-- Nome que a equipe vê na conexão de WhatsApp.
--
-- `name` não pode mudar: é por ele que o provedor encontra a instância. NULL usa
-- o próprio `name`, como era até aqui.
ALTER TABLE whatsapp_instance ADD COLUMN IF NOT EXISTS nome_exibicao VARCHAR(100);
