import 'package:api_client/api_client.dart' as proto;
import 'package:fixnum/fixnum.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/contato.dart';
import '../../domain/model/resultado_ia_em_lote.dart';
import '../../domain/model/agenda.dart';
import '../../domain/model/importacao.dart';
import '../../domain/model/resultado_lista_branca.dart';
import '../../domain/model/uniao.dart';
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
  origem: c.origem,
  cargo: c.cargo,
  setor: c.setor,
  segmento: c.segmento,
  observacoes: c.observacoes,
  // Servidor anterior às listas: vale o e-mail e o telefone do cadastro.
  emails: c.emails.isEmpty && c.email.isNotEmpty
      ? [EmailDeContato(id: 0, email: c.email, principal: true)]
      : _emails(c.emails),
  numeros: c.numeros.isEmpty && c.telefone.isNotEmpty
      ? [NumeroDeContato(id: 0, telefone: c.telefone, principal: true)]
      : _numeros(c.numeros),
  empresas: _empresas(c.empresas),
);

/// O servidor manda a principal primeiro, mesmo quando nenhuma tem a marca (a
/// principal foi excluída): a primeira é a que vale.
List<EmpresaDeContato> _empresas(Iterable<proto.EmpresaDoContato> empresas) => [
  for (final (i, e) in empresas.indexed)
    EmpresaDeContato(clienteId: e.clienteId, nome: e.nome, principal: i == 0),
];

List<EmailDeContato> _emails(Iterable<proto.EmailDoContato> emails) => [
  for (final e in emails)
    EmailDeContato(
      id: e.id,
      email: e.email,
      rotulo: e.rotulo,
      principal: e.principal,
      pelaIa: e.pelaIa,
    ),
];

List<NumeroDeContato> _numeros(Iterable<proto.NumeroDoContato> numeros) => [
  for (final n in numeros)
    NumeroDeContato(
      id: n.id,
      telefone: n.telefone,
      rotulo: n.rotulo,
      principal: n.principal,
      tipo: n.tipo,
      naListaBranca: n.naListaBranca,
    ),
];

final class ListarContatosDatasource
    implements Datasource<PaginaDeContatos, ListarContatosParameters> {
  final proto.AdminServiceClient _client;

  const ListarContatosDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<PaginaDeContatos> call(ListarContatosParameters parameters) async {
    // `limite` vai zerado de propósito: o servidor aplica o padrão dele, e
    // fixar um número aqui faria o cliente e o servidor discordarem do teto.
    final resp = await _client.listMyContatos(
      proto.ListMyContatosRequest(
        busca: parameters.busca,
        cursor: parameters.cursor,
        contatoId: parameters.contatoId,
      ),
    );
    return PaginaDeContatos(
      contatos: resp.contatos.map(_contato).toList(),
      proximoCursor: resp.proximoCursor,
      total: resp.total.toInt(),
    );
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
        cargo: parameters.cargo,
        setor: parameters.setor,
        segmento: parameters.segmento,
        observacoes: parameters.observacoes,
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
        // `null` não viaja: no servidor, ausente é "não mexe".
        nomeContato: parameters.nomeContato,
        cargo: parameters.cargo,
        setor: parameters.setor,
        segmento: parameters.segmento,
        observacoes: parameters.observacoes,
        telefone: parameters.telefone,
      ),
    );
    return unit;
  }
}

/// F1 (plano 47) — acrescenta ou altera um e-mail; devolve a lista como ficou.
final class SalvarEmailDatasource
    implements Datasource<List<EmailDeContato>, SalvarEmailParameters> {
  final proto.AdminServiceClient _client;

  const SalvarEmailDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<EmailDeContato>> call(SalvarEmailParameters parameters) async {
    final resp = parameters.emailId == 0
        ? await _client.adicionarEmailDoContato(
            proto.AdicionarEmailDoContatoRequest(
              contatoId: parameters.contatoId,
              email: parameters.email,
              rotulo: parameters.rotulo,
              principal: parameters.principal,
            ),
          )
        : await _client.atualizarEmailDoContato(
            proto.AtualizarEmailDoContatoRequest(
              contatoId: parameters.contatoId,
              emailId: parameters.emailId,
              email: parameters.email,
              rotulo: parameters.rotulo,
              principal: parameters.principal,
            ),
          );
    return _emails(resp.emails);
  }
}

final class RemoverEmailDatasource
    implements Datasource<List<EmailDeContato>, RemoverEmailParameters> {
  final proto.AdminServiceClient _client;

  const RemoverEmailDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<EmailDeContato>> call(RemoverEmailParameters parameters) async {
    final resp = await _client.removerEmailDoContato(
      proto.RemoverEmailDoContatoRequest(
        contatoId: parameters.contatoId,
        emailId: parameters.emailId,
      ),
    );
    return _emails(resp.emails);
  }
}

/// O servidor não gravou: o número é de outro contato.
final class NumeroJaCadastrado implements Exception {
  final int contatoId;
  final String nome;

  const NumeroJaCadastrado({required this.contatoId, required this.nome});
}

/// F4 (plano 47) — acrescenta, altera ou remove um número; devolve a lista como
/// ficou.
final class AlterarNumeroDatasource
    implements Datasource<List<NumeroDeContato>, AlterarNumeroParameters> {
  final proto.AdminServiceClient _client;

  const AlterarNumeroDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<NumeroDeContato>> call(AlterarNumeroParameters parameters) async {
    final resp = switch (parameters.acao) {
      AcaoNoNumero.adicionar => await _client.adicionarNumeroDoContato(
        proto.AdicionarNumeroDoContatoRequest(
          contatoId: parameters.contatoId,
          telefone: parameters.telefone,
          rotulo: parameters.rotulo,
          principal: parameters.principal,
        ),
      ),
      AcaoNoNumero.alterar => await _client.atualizarNumeroDoContato(
        proto.AtualizarNumeroDoContatoRequest(
          contatoId: parameters.contatoId,
          numeroId: parameters.numeroId,
          rotulo: parameters.rotulo,
          principal: parameters.principal,
        ),
      ),
      AcaoNoNumero.remover => await _client.removerNumeroDoContato(
        proto.RemoverNumeroDoContatoRequest(
          contatoId: parameters.contatoId,
          numeroId: parameters.numeroId,
        ),
      ),
    };
    if (resp.outroContatoId != 0) {
      throw NumeroJaCadastrado(
        contatoId: resp.outroContatoId,
        nome: resp.outroContatoNome,
      );
    }
    return _numeros(resp.numeros);
  }
}

/// F2 (plano 47) — liga, desliga ou torna principal uma empresa; devolve a
/// lista como ficou.
final class AlterarEmpresaDatasource
    implements Datasource<List<EmpresaDeContato>, AlterarEmpresaParameters> {
  final proto.AdminServiceClient _client;

  const AlterarEmpresaDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<EmpresaDeContato>> call(
    AlterarEmpresaParameters parameters,
  ) async {
    if (parameters.acao == AcaoNaEmpresa.tornarPrincipal) {
      final resp = await _client.definirEmpresaPrincipal(
        proto.DefinirEmpresaPrincipalRequest(
          contatoId: parameters.contatoId,
          clienteId: parameters.clienteId,
        ),
      );
      return _empresas(resp.empresas);
    }
    await _client.vincularMyContatoCliente(
      proto.VincularMyContatoClienteRequest(
        clienteId: parameters.clienteId,
        contatoId: parameters.contatoId,
        vincular: parameters.acao == AcaoNaEmpresa.ligar,
      ),
    );
    final resp = await _client.listarClientesDoContato(
      proto.ListarClientesDoContatoRequest(contatoId: parameters.contatoId),
    );
    return _empresas(resp.empresas);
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

/// D2 (plano 44) — as contagens do contrato no modelo da tela. Público para
/// a sincronização da agenda (B3) reaproveitar.
ContagensImportacao contagensDoProto(proto.ContagensDeImportacao c) =>
    ContagensImportacao(
      novos: c.novos,
      nomesAAtualizar: c.nomesAAtualizar,
      semAlteracao: c.semAlteracao,
      excluidosAntes: c.excluidosAntes,
      naListaBranca: c.naListaBranca,
      semTelefone: c.semTelefone,
      duplicados: c.duplicados,
      nomesDeClientesAAtualizar: c.nomesDeClientesAAtualizar,
      soNomeDePerfil: c.soNomeDePerfil,
      gruposEOutros: c.gruposEOutros,
      acimaDoTeto: c.acimaDoTeto,
      aAplicar: c.aAplicar,
      numerosAAcrescentar: c.numerosAAcrescentar,
      aRevisar: c.aRevisar,
      numerosIgnorados: c.numerosIgnorados,
      numerosDeExcluidos: c.numerosDeExcluidos,
      numerosAlemDoLimite: c.numerosAlemDoLimite,
    );

/// D2 — prévia ou confirmação de um arquivo `.vcf`/`.csv`.
final class ImportarArquivoDatasource
    implements
        Datasource<ResultadoImportacaoArquivo, ImportarArquivoParameters> {
  final proto.AdminServiceClient _client;

  const ImportarArquivoDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ResultadoImportacaoArquivo> call(
    ImportarArquivoParameters parameters,
  ) async {
    final m = parameters.mapeamento;
    final resp = await _client.importarContatosDeArquivo(
      proto.ImportarContatosDeArquivoRequest(
        nomeArquivo: parameters.nomeArquivo,
        conteudo: parameters.conteudo,
        simulacao: parameters.simulacao,
        esperado: parameters.esperado,
        conteudoSha256: parameters.conteudoSha256,
        iaAtiva: parameters.iaAtiva,
        naoRenomearDeClientes: parameters.naoRenomearDeClientes,
        mapeamento: m == null
            ? null
            : proto.MapeamentoDeColunas(
                colunaNome: m.colunaNome,
                colunaSobrenome: m.colunaSobrenome,
                colunasTelefone: m.colunasTelefone,
              ),
      ),
    );
    return ResultadoImportacaoArquivo(
      simulacao: resp.simulacao,
      aplicado: resp.aplicado,
      contagens: contagensDoProto(resp.contagens),
      formato: resp.formato,
      conteudoSha256: resp.conteudoSha256,
      importacaoId: resp.importacaoId,
      erros: [
        for (final e in resp.erros)
          ErroDeLinhaImportacao(linha: e.linha, motivo: e.motivo),
      ],
      totalErros: resp.totalErros,
      camposDesconhecidos: resp.camposDesconhecidos,
      acentosSuspeitos: resp.acentosSuspeitos,
      exemplosAcentos: List.unmodifiable(resp.exemplosAcentos),
      precisaMapeamento: resp.precisaMapeamento,
      colunas: List.unmodifiable(resp.colunas),
      amostra: [for (final l in resp.amostra) List.unmodifiable(l.celulas)],
      registrosNoArquivo: resp.registrosNoArquivo,
      numerosGerados: resp.numerosGerados,
    );
  }
}

/// D2 — os lotes de importação do tenant.
final class ListarImportacoesDatasource
    implements Datasource<List<LoteDeImportacao>, ListarImportacoesParameters> {
  final proto.AdminServiceClient _client;

  const ListarImportacoesDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<List<LoteDeImportacao>> call(
    ListarImportacoesParameters parameters,
  ) async {
    final resp = await _client.listarImportacoesDeContatos(
      proto.ListarImportacoesDeContatosRequest(),
    );
    return [
      for (final l in resp.itens)
        LoteDeImportacao(
          id: l.id,
          criadoEm: DateTime.fromMillisecondsSinceEpoch(l.criadoEm.toInt()),
          origem: l.origem,
          gatilho: l.gatilho,
          criados: l.criados,
          renomeados: l.renomeados,
          removiveis: l.removiveis,
          numeros: l.numeros,
          numerosRemoviveis: l.numerosRemoviveis,
          desfeita: l.desfeita,
          podeDesfazer: l.podeDesfazer,
        ),
    ];
  }
}

/// D2 — desfaz um lote.
final class DesfazerImportacaoDatasource
    implements Datasource<ResultadoDesfazer, DesfazerImportacaoParameters> {
  final proto.AdminServiceClient _client;

  const DesfazerImportacaoDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ResultadoDesfazer> call(
    DesfazerImportacaoParameters parameters,
  ) async {
    final resp = await _client.desfazerImportacaoDeContatos(
      proto.DesfazerImportacaoDeContatosRequest(
        importacaoId: parameters.importacaoId,
      ),
    );
    return ResultadoDesfazer(
      removidos: resp.removidos,
      mantidos: resp.mantidos,
      numerosRemovidos: resp.numerosRemovidos,
    );
  }
}

/// B3 (plano 44) — as conexões do tenant com o estado da agenda.
final class ListarConexoesComAgendaDatasource
    implements
        Datasource<List<ConexaoComAgenda>, ListarConexoesComAgendaParameters> {
  final proto.AdminServiceClient _client;

  const ListarConexoesComAgendaDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<List<ConexaoComAgenda>> call(
    ListarConexoesComAgendaParameters parameters,
  ) async {
    final resp = await _client.listMyWhatsappInstances(
      proto.ListMyWhatsappInstancesRequest(),
    );
    return [
      for (final c in resp.instancias)
        ConexaoComAgenda(
          id: c.id,
          nome: c.name,
          conectada: c.connectionState == 'connected',
          disponivel: c.agendaDisponivel,
          perguntaPendente: c.agendaPerguntaPendente,
          sincronizacaoPendente: c.agendaSincronizacaoPendente,
        ),
    ];
  }
}

/// B3 — prévia ou confirmação da sincronização da agenda.
final class SincronizarAgendaDatasource
    implements
        Datasource<ResultadoSincronizacaoAgenda, SincronizarAgendaParameters> {
  final proto.AdminServiceClient _client;

  const SincronizarAgendaDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ResultadoSincronizacaoAgenda> call(
    SincronizarAgendaParameters parameters,
  ) async {
    final resp = await _client.sincronizarContatosDaAgenda(
      proto.SincronizarContatosDaAgendaRequest(
        instanceId: parameters.instanceId,
        simulacao: parameters.simulacao,
        esperado: parameters.esperado,
        iaAtiva: parameters.iaAtiva,
        naoRenomearDeClientes: parameters.naoRenomearDeClientes,
        gatilho: parameters.gatilho,
      ),
    );
    return ResultadoSincronizacaoAgenda(
      simulacao: resp.simulacao,
      aplicado: resp.aplicado,
      contagens: contagensDoProto(resp.contagens),
      importacaoId: resp.importacaoId,
    );
  }
}

/// B3 — só a contagem da agenda (polling depois do pareamento).
final class ContarAgendaDatasource
    implements Datasource<ContagemAgenda, ConexaoAgendaParameters> {
  final proto.AdminServiceClient _client;

  const ContarAgendaDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<ContagemAgenda> call(ConexaoAgendaParameters parameters) async {
    final resp = await _client.contarAgendaDaConexao(
      proto.MyWhatsappInstanceIdRequest(id: parameters.instanceId),
    );
    return ContagemAgenda(
      comNomeDaAgenda: resp.comNomeDaAgenda,
      total: resp.total,
    );
  }
}

/// B3 — grava a resposta da pergunta do pareamento.
final class ResponderPerguntaAgendaDatasource
    implements Datasource<bool, ResponderPerguntaAgendaParameters> {
  final proto.AdminServiceClient _client;

  const ResponderPerguntaAgendaDatasource({
    required proto.AdminServiceClient client,
    // ignore: prefer_initializing_formals
  }) : _client = client;

  @override
  Future<bool> call(ResponderPerguntaAgendaParameters parameters) async {
    final resp = await _client.responderPerguntaDaAgenda(
      proto.ResponderPerguntaDaAgendaRequest(
        instanceId: parameters.instanceId,
        sincronizar: parameters.sincronizar,
      ),
    );
    return resp.alterado;
  }
}

DateTime _data(Int64 ms) => DateTime.fromMillisecondsSinceEpoch(ms.toInt());

PessoaDaUniao _contatoDaUniao(proto.ContatoDaUniao c) => PessoaDaUniao(
  id: c.id,
  nome: c.nome,
  telefone: c.telefone,
  empresa: c.empresa,
  criadoEm: _data(c.criadoEm),
  numeros: c.numeros,
  emails: c.emails,
  empresas: c.empresas,
  conversas: c.conversas,
  conversasAbertas: c.conversasAbertas,
  iaAtiva: c.iaAtiva,
  comNumeroIgnorado: c.comNumeroIgnorado,
);

/// F5 (plano 47).
final class PreverUniaoDatasource
    implements Datasource<PreviaDaUniao, PreverUniaoParameters> {
  final proto.AdminServiceClient _client;

  const PreverUniaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<PreviaDaUniao> call(PreverUniaoParameters parameters) async {
    final resp = await _client.preverUniaoDeContatos(
      proto.PreverUniaoDeContatosRequest(
        principalId: parameters.principalId,
        unidoId: parameters.unidoId,
      ),
    );
    return PreviaDaUniao(
      principal: _contatoDaUniao(resp.principal),
      unido: _contatoDaUniao(resp.unido),
      conflitos: [
        for (final c in resp.conflitos)
          CampoEmConflito(
            campo: c.campo,
            doPrincipal: c.doPrincipal,
            doUnido: c.doUnido,
          ),
      ],
      iaAtiva: resp.iaAtiva,
      resumo: resp.resumo,
    );
  }
}

/// F5 (plano 47).
final class JuntarContatosDatasource
    implements Datasource<ResultadoDaUniao, JuntarContatosParameters> {
  final proto.AdminServiceClient _client;

  const JuntarContatosDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<ResultadoDaUniao> call(JuntarContatosParameters parameters) async {
    final resp = await _client.juntarContatos(
      proto.JuntarContatosRequest(
        principalId: parameters.principalId,
        unidoId: parameters.unidoId,
        camposDoUnido: parameters.camposDoUnido,
        resumo: parameters.resumo,
      ),
    );
    return ResultadoDaUniao(
      uniaoId: resp.uniaoId,
      conversas: resp.conversas,
      numeros: resp.numeros,
    );
  }
}

/// F5 (plano 47).
final class ListarUnioesDatasource
    implements Datasource<List<UniaoFeita>, ListarUnioesParameters> {
  final proto.AdminServiceClient _client;

  const ListarUnioesDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<UniaoFeita>> call(ListarUnioesParameters parameters) async {
    final resp = await _client.listarUnioesDeContatos(
      proto.ListarUnioesDeContatosRequest(),
    );
    return [
      for (final u in resp.itens)
        UniaoFeita(
          id: u.id,
          principalNome: u.principalNome,
          unidoNome: u.unidoNome,
          conversas: u.conversas,
          criadoEm: _data(u.criadoEm),
          expiraEm: _data(u.expiraEm),
          feitaPor: u.feitaPor,
          desfeita: u.desfeita,
          podeDesfazer: u.podeDesfazer,
        ),
    ];
  }
}

/// F5 (plano 47).
final class DesfazerUniaoDatasource
    implements Datasource<ResultadoDesfazerUniao, DesfazerUniaoParameters> {
  final proto.AdminServiceClient _client;

  const DesfazerUniaoDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<ResultadoDesfazerUniao> call(
    DesfazerUniaoParameters parameters,
  ) async {
    final resp = await _client.desfazerUniaoDeContatos(
      proto.DesfazerUniaoDeContatosRequest(uniaoId: parameters.uniaoId),
    );
    return ResultadoDesfazerUniao(
      camposMantidos: resp.camposMantidos.toList(),
      conversas: resp.conversas,
    );
  }
}

/// F5c (plano 47).
final class ListarSugestoesDatasource
    implements Datasource<List<SugestaoDeUniao>, ListarSugestoesParameters> {
  final proto.AdminServiceClient _client;

  const ListarSugestoesDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<List<SugestaoDeUniao>> call(
    ListarSugestoesParameters parameters,
  ) async {
    final resp = await _client.listarSugestoesDeUniao(
      proto.ListarSugestoesDeUniaoRequest(),
    );
    return [
      for (final s in resp.itens)
        SugestaoDeUniao(
          a: _contatoDaUniao(s.a),
          b: _contatoDaUniao(s.b),
          motivos: s.motivos.toList(),
          forte: s.forte,
        ),
    ];
  }
}

/// F5c (plano 47).
final class MarcarDistintosDatasource
    implements Datasource<Unit, MarcarDistintosParameters> {
  final proto.AdminServiceClient _client;

  const MarcarDistintosDatasource({required proto.AdminServiceClient client})
    // ignore: prefer_initializing_formals
    : _client = client;

  @override
  Future<Unit> call(MarcarDistintosParameters parameters) async {
    await _client.marcarContatosDistintos(
      proto.MarcarContatosDistintosRequest(
        contatoAId: parameters.contatoA,
        contatoBId: parameters.contatoB,
      ),
    );
    return unit;
  }
}
