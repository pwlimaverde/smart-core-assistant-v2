-- Chave de reserva da transcrição de áudio.
--
-- Os motores de IA já sabiam tentar a OpenAI quando a Groq falha, mas nada lhes
-- entregava a chave. A reserva tem setting própria, em vez de reaproveitar a
-- `OPENAI_API_KEY`: aquela costuma estar cadastrada por causa dos embeddings, e
-- reusá-la ligaria uma cobrança nova sem ninguém ter pedido. Vazia = desligada.
INSERT INTO settings_manager_coresettings (key, value, encrypted, description) VALUES
    ('TRANSCRICAO_OPENAI_RESERVA_API_KEY', '', TRUE,
     'Chave da OpenAI usada só quando a Groq falha ou não devolve texto ao transcrever um áudio. Gera cobrança na OpenAI. Vazia = sem reserva. Cadastre marcada como cifrada.')
ON CONFLICT (key) DO NOTHING;
