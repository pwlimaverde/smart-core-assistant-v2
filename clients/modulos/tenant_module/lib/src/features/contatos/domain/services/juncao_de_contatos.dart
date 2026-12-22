import 'package:return_success_or_error/return_success_or_error.dart';

import '../errors/contatos_errors.dart';
import '../model/uniao.dart';
import '../parameters/contatos_parameters.dart';
import '../usecases/contatos_usecases.dart';

/// F5 (plano 47) — juntar dois contatos da mesma pessoa e desfazer.
///
/// Fica fora do controller da lista: a junção também parte do cadastro, quando
/// o número digitado já é de outro contato.
final class JuncaoDeContatos {
  final PreverUniaoUsecase _prever;
  final JuntarContatosUsecase _juntar;
  final ListarUnioesUsecase _listar;
  final DesfazerUniaoUsecase _desfazer;
  final ListarSugestoesUsecase _sugerir;
  final MarcarDistintosUsecase _marcarDistintos;

  const JuncaoDeContatos({
    required this._prever,
    required this._juntar,
    required this._listar,
    required this._desfazer,
    required this._sugerir,
    required this._marcarDistintos,
  });

  Future<ReturnSuccessOrError<PreviaDaUniao, ContatosError>> prever({
    required int principalId,
    required int unidoId,
  }) => _prever(
    PreverUniaoParameters(principalId: principalId, unidoId: unidoId),
  );

  Future<ReturnSuccessOrError<ResultadoDaUniao, ContatosError>> juntar(
    JuntarContatosParameters p,
  ) => _juntar(p);

  Future<ReturnSuccessOrError<List<UniaoFeita>, ContatosError>> listar() =>
      _listar(const ListarUnioesParameters());

  Future<ReturnSuccessOrError<ResultadoDesfazerUniao, ContatosError>> desfazer(
    int uniaoId,
  ) => _desfazer(DesfazerUniaoParameters(uniaoId: uniaoId));

  /// F5c — os possíveis duplicados, os mais prováveis primeiro.
  Future<ReturnSuccessOrError<List<SugestaoDeUniao>, ContatosError>>
  sugestoes() => _sugerir(const ListarSugestoesParameters());

  /// F5c — "Não são a mesma pessoa".
  Future<ReturnSuccessOrError<Unit, ContatosError>> marcarDistintos(
    int contatoA,
    int contatoB,
  ) => _marcarDistintos(
    MarcarDistintosParameters(contatoA: contatoA, contatoB: contatoB),
  );
}
