import 'package:api_client/api_client.dart' as proto;
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/conexao.dart';
import '../../domain/model/provedor_canal.dart';
import '../../domain/parameters/conexoes_parameters.dart';

Conexao _paraDominio(proto.MyWhatsappInstance c) => Conexao(
  id: c.id,
  nome: c.name,
  telefone: c.phoneNumber,
  estado: c.connectionState,
  ativa: c.active,
  criadaEm: DateTime.fromMillisecondsSinceEpoch(c.createdAt.toInt()),
  respostaBot: c.respostaBot,
  departamentoId: c.departamentoId,
  departamentoNome: c.departamentoNome,
);

final class ListarConexoesDatasource
    implements Datasource<List<Conexao>, NoParams> {
  final proto.AdminServiceClient _client;

  const ListarConexoesDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<Conexao>> call(NoParams parameters) async {
    final resp = await _client.listMyWhatsappInstances(
      proto.ListMyWhatsappInstancesRequest(),
    );
    return resp.instancias.map(_paraDominio).toList();
  }
}

final class ReconectarConexaoDatasource
    implements Datasource<Unit, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const ReconectarConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(ConexaoIdParameters parameters) async {
    await _client.reconnectMyWhatsappInstance(
      proto.MyWhatsappInstanceIdRequest(id: parameters.id),
    );
    return unit;
  }
}

final class RemoverConexaoDatasource
    implements Datasource<Unit, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const RemoverConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(ConexaoIdParameters parameters) async {
    await _client.deleteMyWhatsappInstance(
      proto.MyWhatsappInstanceIdRequest(id: parameters.id),
    );
    return unit;
  }
}

final class CriarConexaoDatasource
    implements Datasource<ConexaoCriada, CriarConexaoParameters> {
  final proto.AdminServiceClient _client;

  const CriarConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<ConexaoCriada> call(CriarConexaoParameters parameters) async {
    final resp = await _client.createMyWhatsappInstance(
      proto.CreateMyWhatsappInstanceRequest(
        instanceName: parameters.nome,
        provider: parameters.provedor,
      ),
    );
    return ConexaoCriada(id: resp.id, nome: resp.instanceName);
  }
}

final class EstadoPareamentoDatasource
    implements Datasource<EstadoPareamento, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const EstadoPareamentoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<EstadoPareamento> call(ConexaoIdParameters parameters) async {
    final resp = await _client.getMyWhatsappInstanceStatus(
      proto.GetMyWhatsappInstanceStatusRequest(id: parameters.id),
    );
    return EstadoPareamento(
      estado: resp.connectionState,
      qrCode: resp.qrCode,
      agendaPerguntaPendente: resp.agendaPerguntaPendente,
      recuperacao: resp.recuperacao,
    );
  }
}

/// D3 — liga/desliga a IA para a conexão inteira.
final class DefinirRespostaBotDatasource
    implements Datasource<bool, RespostaBotParameters> {
  final proto.AdminServiceClient _client;

  const DefinirRespostaBotDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<bool> call(RespostaBotParameters parameters) async {
    final resp = await _client.definirRespostaBotInstancia(
      proto.DefinirRespostaBotInstanciaRequest(
        id: parameters.id,
        habilitado: parameters.habilitado,
      ),
    );
    return resp.habilitado;
  }
}

/// P7 — encerra a sessão sem apagar a conexão.
final class DesconectarConexaoDatasource
    implements Datasource<Unit, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const DesconectarConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(ConexaoIdParameters parameters) async {
    await _client.desconectarMyWhatsappInstance(
      proto.MyWhatsappInstanceIdRequest(id: parameters.id),
    );
    return unit;
  }
}

/// P7 — para qual departamento este número roteia.
final class DefinirDepartamentoDaConexaoDatasource
    implements Datasource<Unit, DepartamentoDaConexaoParameters> {
  final proto.AdminServiceClient _client;

  const DefinirDepartamentoDaConexaoDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<Unit> call(DepartamentoDaConexaoParameters parameters) async {
    await _client.definirDepartamentoDaConexao(
      proto.DefinirDepartamentoDaConexaoRequest(
        id: parameters.id,
        departamentoId: parameters.departamentoId,
      ),
    );
    return unit;
  }
}

/// Troca o nome que a equipe vê na conexão.
final class RenomearConexaoDatasource
    implements Datasource<Unit, RenomearConexaoParameters> {
  final proto.AdminServiceClient _client;

  const RenomearConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(RenomearConexaoParameters parameters) async {
    await _client.renameMyWhatsappInstance(
      proto.RenameMyWhatsappInstanceRequest(
        id: parameters.id,
        nome: parameters.nome,
      ),
    );
    return unit;
  }
}

/// P7 — o detalhe da conexão.
final class DetalheDaConexaoDatasource
    implements Datasource<DetalheConexao, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const DetalheDaConexaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<DetalheConexao> call(ConexaoIdParameters parameters) async {
    final resp = await _client.detalheDaConexao(
      proto.DetalheDaConexaoRequest(id: parameters.id),
    );
    final checagem = resp.ultimaChecagem.toInt();
    return DetalheConexao(
      conexao: _paraDominio(resp.conexao),
      instanciaNoProvedor: resp.instanciaNoProvedor,
      atendimentosAbertos: resp.atendimentosAbertos,
      mensagens24h: resp.mensagens24h,
      // 0 é "nunca conferida", não 1970: mostrar a data da época seria pior do
      // que não mostrar nada.
      ultimaChecagem: checagem == 0
          ? null
          : DateTime.fromMillisecondsSinceEpoch(checagem),
    );
  }
}

/// P9 — as mensagens que ficaram sem destino.
final class ListarNaoEntreguesDatasource
    implements Datasource<List<MensagemParada>, NoParams> {
  final proto.AdminServiceClient _client;

  const ListarNaoEntreguesDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<MensagemParada>> call(NoParams parameters) async {
    final resp = await _client.listMyMensagensNaoEntregues(
      proto.ListMyMensagensNaoEntreguesRequest(),
    );
    return [
      for (final m in resp.itens)
        MensagemParada(
          id: m.id,
          atendimentoId: m.atendimentoId,
          motivo: m.motivo,
          criadaEm: DateTime.fromMillisecondsSinceEpoch(m.criadoEm.toInt()),
          trecho: m.trecho,
          contato: m.contato,
        ),
    ];
  }
}

/// P9 — devolve a mensagem ao outbox.
final class ReenviarNaoEntregueDatasource
    implements Datasource<DesfechoReenvio, ConexaoIdParameters> {
  final proto.AdminServiceClient _client;

  const ReenviarNaoEntregueDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<DesfechoReenvio> call(ConexaoIdParameters parameters) async {
    final resp = await _client.reenviarMensagemNaoEntregue(
      proto.ReenviarMensagemNaoEntregueRequest(id: parameters.id),
    );
    return DesfechoReenvio.doServidor(resp.status);
  }
}

/// Contrato de canal — o catálogo de provedores, como o servidor o declara.
ProvedorCanal provedorDoProto(proto.ProvedorDeCanal p) => ProvedorCanal(
  id: p.id,
  tipoCanal: p.tipoCanal,
  nome: p.nome,
  descricao: p.descricao,
  modo: ModoConexao.doServidor(p.modoConexao),
  estagio: p.estagio,
  habilitado: p.habilitado,
  motivoIndisponivel: p.motivoIndisponivel,
  campos: [
    for (final c in p.campos)
      CampoCanal(
        chave: c.chave,
        rotulo: c.rotulo,
        tipo: TipoCampoCanal.doServidor(c.tipo),
        obrigatorio: c.obrigatorio,
        ajuda: c.ajuda,
      ),
  ],
  capacidades: p.capacidades.toSet(),
);

final class ListarProvedoresDatasource
    implements Datasource<List<ProvedorCanal>, NoParams> {
  final proto.AdminServiceClient _client;

  const ListarProvedoresDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<ProvedorCanal>> call(NoParams parameters) async {
    final resp = await _client.listMyChannelProviders(
      proto.ListMyChannelProvidersRequest(),
    );
    return resp.provedores.map(provedorDoProto).toList();
  }
}

/// Contrato de canal — conexão por credenciais. Os valores vão como pares
/// (o contrato não usa `map<>`).
final class ConectarCanalDatasource
    implements Datasource<CanalConectado, ConectarCanalParameters> {
  final proto.AdminServiceClient _client;

  const ConectarCanalDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<CanalConectado> call(ConectarCanalParameters parameters) async {
    final resp = await _client.connectMyChannel(
      proto.ConnectMyChannelRequest(
        provider: parameters.provedor,
        instanceName: parameters.nome,
        campos: [
          for (final e in parameters.valores.entries)
            proto.ValorDeCampoCanal(chave: e.key, valor: e.value),
        ],
      ),
    );
    return CanalConectado(
      id: resp.id,
      nome: resp.instanceName,
      provedor: resp.provider,
      telefone: resp.phoneNumber,
      estado: resp.connectionState,
      webhookUrl: resp.webhookUrl,
      instrucoes: resp.instrucoes,
    );
  }
}
