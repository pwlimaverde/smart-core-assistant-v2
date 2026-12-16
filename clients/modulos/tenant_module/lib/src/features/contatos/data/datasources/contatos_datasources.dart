import 'package:api_client/api_client.dart' as proto;
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/contato.dart';
import '../../domain/model/resultado_ia_em_lote.dart';
import '../../domain/model/resultado_lista_branca.dart';
import '../../domain/parameters/contatos_parameters.dart';

Contato _contato(proto.MyContato c) => Contato(
  id: c.id,
  telefone: c.telefone,
  nomeContato: c.nomeContato,
  nomePerfilWhatsapp: c.nomePerfilWhatsapp,
  email: c.email,
  ativo: c.ativo,
  ultimaInteracao: DateTime.fromMillisecondsSinceEpoch(
    c.ultimaInteracao.toInt(),
  ),
  cadastradoEm: DateTime.fromMillisecondsSinceEpoch(c.cadastradoEm.toInt()),
  fotoUrl: c.fotoUrl,
  // Servidor anterior ao campo não o manda: todo contato tinha a IA ligada.
  iaAtiva: c.hasIaAtiva() ? c.iaAtiva : true,
  miniaturaUrl: c.miniaturaUrl,
  // A2 — servidor anterior ao campo não o manda: fora da lista.
  naListaBranca: c.hasNaListaBranca() && c.naListaBranca,
);

final class ListarContatosDatasource
    implements Datasource<List<Contato>, ListarContatosParameters> {
  final proto.AdminServiceClient _client;

  const ListarContatosDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<Contato>> call(ListarContatosParameters parameters) async {
    // `limite` vai zerado de propósito: o servidor aplica o padrão dele, e
    // fixar um número aqui faria o cliente e o servidor discordarem do teto.
    final resp = await _client.listMyContatos(
      proto.ListMyContatosRequest(busca: parameters.busca),
    );
    return resp.contatos.map(_contato).toList();
  }
}

final class CriarContatoDatasource
    implements Datasource<Contato, CriarContatoParameters> {
  final proto.AdminServiceClient _client;

  const CriarContatoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Contato> call(CriarContatoParameters parameters) async {
    final resp = await _client.createMyContato(
      proto.CreateMyContatoRequest(
        telefone: parameters.telefone,
        nomeContato: parameters.nomeContato,
        email: parameters.email,
      ),
    );
    // O contato volta com o telefone já normalizado — é ele que a tela mostra
    // depois de salvar, e não o que foi digitado.
    return _contato(resp.contato);
  }
}

final class AtualizarContatoDatasource
    implements Datasource<Unit, AtualizarContatoParameters> {
  final proto.AdminServiceClient _client;

  const AtualizarContatoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(AtualizarContatoParameters parameters) async {
    await _client.updateMyContato(
      proto.UpdateMyContatoRequest(
        id: parameters.id,
        nomeContato: parameters.nomeContato,
        email: parameters.email,
        telefone: parameters.telefone,
      ),
    );
    return unit;
  }
}

final class DefinirContatoAtivoDatasource
    implements Datasource<Unit, DefinirContatoAtivoParameters> {
  final proto.AdminServiceClient _client;

  const DefinirContatoAtivoDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<Unit> call(DefinirContatoAtivoParameters parameters) async {
    await _client.definirMyContatoAtivo(
      proto.DefinirMyContatoAtivoRequest(
        id: parameters.id,
        ativo: parameters.ativo,
      ),
    );
    return unit;
  }
}

/// F3 — liga ou desliga a IA de um contato.
final class DefinirIaDoContatoDatasource
    implements Datasource<Unit, DefinirIaDoContatoParameters> {
  final proto.AdminServiceClient _client;

  const DefinirIaDoContatoDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<Unit> call(DefinirIaDoContatoParameters parameters) async {
    await _client.definirIaDoContato(
      proto.DefinirIaDoContatoRequest(
        id: parameters.id,
        habilitado: parameters.habilitado,
      ),
    );
    return unit;
  }
}

/// F6 — simulação ou confirmação do lote de IA.
final class DefinirIaEmLoteDatasource
    implements Datasource<ResultadoIaEmLote, IaEmLoteParametros> {
  final proto.AdminServiceClient _client;

  const DefinirIaEmLoteDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ResultadoIaEmLote> call(IaEmLoteParametros parameters) async {
    final resp = await _client.definirIaDosContatosEmLote(
      proto.DefinirIaDosContatosEmLoteRequest(
        habilitado: parameters.habilitado,
        busca: parameters.busca,
        simulacao: parameters.simulacao,
        esperado: parameters.esperado,
      ),
    );
    return ResultadoIaEmLote(
      simulacao: resp.simulacao,
      aplicado: resp.aplicado,
      totalNoFiltro: resp.totalNoFiltro,
      aAlterar: resp.aAlterar,
      jaNoEstado: resp.jaNoEstado,
      ignoradosInativos: resp.ignoradosInativos,
      naListaBranca: resp.naListaBranca,
    );
  }
}

/// A2 (plano 44) — simulação ou confirmação da lista branca de um contato.
final class DefinirListaBrancaDatasource
    implements Datasource<ResultadoListaBranca, DefinirListaBrancaParameters> {
  final proto.AdminServiceClient _client;

  const DefinirListaBrancaDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ResultadoListaBranca> call(
    DefinirListaBrancaParameters parameters,
  ) async {
    final resp = await _client.definirListaBrancaDoContato(
      proto.DefinirListaBrancaDoContatoRequest(
        contatoId: parameters.contatoId,
        naLista: parameters.naLista,
        simulacao: parameters.simulacao,
      ),
    );
    return ResultadoListaBranca(
      naLista: resp.naLista,
      atendimentosAbertos: resp.atendimentosAbertos,
      alterado: resp.alterado,
    );
  }
}
