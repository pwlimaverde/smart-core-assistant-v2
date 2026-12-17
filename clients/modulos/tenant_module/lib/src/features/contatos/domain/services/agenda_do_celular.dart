import 'package:return_success_or_error/return_success_or_error.dart';

import '../errors/contatos_errors.dart';
import '../model/agenda.dart';
import '../parameters/contatos_parameters.dart';
import '../usecases/contatos_usecases.dart';

/// B3 (plano 44) — as operações da agenda do celular, usadas pela tela de
/// contatos (botão e faixa) e pelo diálogo de pareamento da tela Conexões.
///
/// Fica fora do controller da lista: o pareamento abre a sincronização sem a
/// tela de contatos montada.
final class AgendaDoCelular {
  final ListarConexoesComAgendaUsecase _listar;
  final SincronizarAgendaUsecase _sincronizar;
  final ContarAgendaUsecase _contar;
  final ResponderPerguntaAgendaUsecase _responder;

  const AgendaDoCelular({
    required ListarConexoesComAgendaUsecase listar,
    required SincronizarAgendaUsecase sincronizar,
    required ContarAgendaUsecase contar,
    required ResponderPerguntaAgendaUsecase responder,
  }) : _listar = listar,
       _sincronizar = sincronizar,
       _contar = contar,
       _responder = responder;

  Future<ReturnSuccessOrError<List<ConexaoComAgenda>, ContatosError>>
  conexoes() => _listar(const ListarConexoesComAgendaParameters());

  Future<ReturnSuccessOrError<ResultadoSincronizacaoAgenda, ContatosError>>
  sincronizar(SincronizarAgendaParameters p) => _sincronizar(p);

  Future<ReturnSuccessOrError<ContagemAgenda, ContatosError>> contar(
    int instanceId,
  ) => _contar(ConexaoAgendaParameters(instanceId: instanceId));

  Future<ReturnSuccessOrError<bool, ContatosError>> responderPergunta({
    required int instanceId,
    required bool sincronizar,
  }) => _responder(
    ResponderPerguntaAgendaParameters(
      instanceId: instanceId,
      sincronizar: sincronizar,
    ),
  );
}
