/// Módulo Operacional (fila/Kanban/chat — WS-6).
///
/// Expõe o módulo (composição no bootstrap), os modelos de domínio que outras
/// camadas consomem e a rota do Kanban. O gateway de plataforma, os datasources,
/// os repositórios e os usecases são detalhe interno de `src/`.
library;

export 'src/features/atendimento/domain/errors/atendimento_errors.dart';
export 'src/features/atendimento/domain/model/atendimento_evento.dart';
export 'src/features/atendimento/domain/model/atendimento_resumo.dart';
export 'src/features/atendimento/domain/model/mensagem_thread.dart';
export 'src/features/atendimento/domain/streams/atendimento_evento_stream.dart';
export 'src/features/atendimento/presentation/routes/kanban_route.dart';
// O app registra o vigia; o quadro e a conversa reabrem o stream na retomada.
export 'src/features/atendimento/presentation/controllers/vigia_de_retomada.dart'
    show VigiaDeRetomada;
export 'src/operacional_module.dart';
// C4 (plano 44): o app do tenant fornece o cadastro com a busca do CNPJ.
export 'src/features/atendimento/domain/model/contato_da_conversa.dart'
    show ClienteDaConversa;
// F1 (plano 47): o app do tenant fornece o cadastro completo do contato.
export 'src/features/atendimento/presentation/cadastro_do_contato.dart'
    show CadastroDoContato;
export 'src/features/atendimento/presentation/completar_pelo_cnpj.dart'
    show AbrirCadastroPeloCnpj, CompletarPeloCnpj;
// C3: o app do tenant fornece a busca de clientes ao quadro; para isso precisa
// enxergar o formato reduzido que o diálogo consome.
export 'src/features/atendimento/domain/model/contato_para_atendimento.dart'
    show BuscarContatos, ContatoParaAtendimento, NumeroParaAtendimento;
// A lista de contatos do tenant mostra a foto com o mesmo avatar do quadro.
export 'src/features/atendimento/presentation/widgets/avatar_do_contato.dart'
    show AvatarDoContato;
