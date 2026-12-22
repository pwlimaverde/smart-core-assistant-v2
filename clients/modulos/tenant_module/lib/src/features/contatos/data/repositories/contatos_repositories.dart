import 'dart:developer' as developer;

import 'package:api_client/api_client.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/contatos_errors.dart';
import '../../domain/model/contato.dart';
import '../../domain/model/resultado_ia_em_lote.dart';
import '../../domain/model/agenda.dart';
import '../../domain/model/importacao.dart';
import '../../domain/model/resultado_lista_branca.dart';
import '../../domain/model/uniao.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../datasources/contatos_datasources.dart' show NumeroJaCadastrado;

ContatosError _traduzir(Object exception, String operacao) {
  final kind = classificarFalhaGrpc(exception);
  developer.log(
    '$operacao falhou: $kind',
    name: 'tenant_module.contatos',
    error: exception,
  );
  final doServidor = exception is GrpcError ? exception.message : null;

  return switch (kind) {
    GrpcFailureKind.notFound => const ContatoNaoEncontrado(),
    // Telefone já cadastrado, ou troca de número barrada pelo histórico. A
    // mensagem é do servidor porque só ele sabe qual dos dois é — e a
    // diferença muda o que a pessoa faz em seguida.
    GrpcFailureKind.alreadyExists ||
    GrpcFailureKind.failedPrecondition => ContatoEmConflito(doServidor),
    GrpcFailureKind.invalidArgument => ContatoInvalido(doServidor),
    // Separados de propósito: sessão expirada não é falta de
    // permissão, e juntar as duas manda a pessoa caçar um acesso
    // que ela já tem.
    GrpcFailureKind.unauthenticated => const ContatosSessaoExpirada(),
    GrpcFailureKind.permissionDenied => const ContatosAcessoNegado(),
    GrpcFailureKind.unknown => const ContatosInesperado(),
    _ => const ContatosIndisponivel(),
  };
}

final class ListarContatosRepository
    extends
        RepositoryBase<
          PaginaDeContatos,
          ListarContatosParameters,
          ContatosError
        > {
  const ListarContatosRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, ListarContatosParameters p) =>
      _traduzir(e, 'listar contatos');
}

final class CriarContatoRepository
    extends RepositoryBase<Contato, CriarContatoParameters, ContatosError> {
  const CriarContatoRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, CriarContatoParameters p) =>
      _traduzir(e, 'criar contato');
}

final class AtualizarContatoRepository
    extends RepositoryBase<Unit, AtualizarContatoParameters, ContatosError> {
  const AtualizarContatoRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    AtualizarContatoParameters p,
  ) => _traduzir(e, 'atualizar contato');
}

final class SalvarEmailRepository
    extends
        RepositoryBase<
          List<EmailDeContato>,
          SalvarEmailParameters,
          ContatosError
        > {
  const SalvarEmailRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, SalvarEmailParameters p) =>
      _traduzir(e, 'salvar e-mail do contato');
}

final class RemoverEmailRepository
    extends
        RepositoryBase<
          List<EmailDeContato>,
          RemoverEmailParameters,
          ContatosError
        > {
  const RemoverEmailRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, RemoverEmailParameters p) =>
      _traduzir(e, 'remover e-mail do contato');
}

final class AlterarNumeroRepository
    extends
        RepositoryBase<
          List<NumeroDeContato>,
          AlterarNumeroParameters,
          ContatosError
        > {
  const AlterarNumeroRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, AlterarNumeroParameters p) =>
      e is NumeroJaCadastrado
      ? NumeroDeOutroContato(contatoId: e.contatoId, nome: e.nome)
      : _traduzir(e, 'alterar número do contato');
}

final class AlterarEmpresaRepository
    extends
        RepositoryBase<
          List<EmpresaDeContato>,
          AlterarEmpresaParameters,
          ContatosError
        > {
  const AlterarEmpresaRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, AlterarEmpresaParameters p) =>
      _traduzir(e, 'alterar empresa do contato');
}

final class DefinirContatoAtivoRepository
    extends RepositoryBase<Unit, DefinirContatoAtivoParameters, ContatosError> {
  const DefinirContatoAtivoRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    DefinirContatoAtivoParameters p,
  ) => _traduzir(e, 'definir contato ativo');
}

final class DefinirIaDoContatoRepository
    extends RepositoryBase<Unit, DefinirIaDoContatoParameters, ContatosError> {
  const DefinirIaDoContatoRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    DefinirIaDoContatoParameters p,
  ) => _traduzir(e, 'definir IA do contato');
}

final class DefinirIaEmLoteRepository
    extends
        RepositoryBase<ResultadoIaEmLote, IaEmLoteParametros, ContatosError> {
  const DefinirIaEmLoteRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, IaEmLoteParametros p) =>
      _traduzir(e, 'IA em lote');
}

final class DefinirListaBrancaRepository
    extends
        RepositoryBase<
          ResultadoListaBranca,
          DefinirListaBrancaParameters,
          ContatosError
        > {
  const DefinirListaBrancaRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    DefinirListaBrancaParameters p,
  ) => _traduzir(e, 'lista branca do contato');
}

final class ImportarArquivoRepository
    extends
        RepositoryBase<
          ResultadoImportacaoArquivo,
          ImportarArquivoParameters,
          ContatosError
        > {
  const ImportarArquivoRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, ImportarArquivoParameters p) =>
      _traduzir(e, 'importar arquivo de contatos');
}

final class ListarImportacoesRepository
    extends
        RepositoryBase<
          List<LoteDeImportacao>,
          ListarImportacoesParameters,
          ContatosError
        > {
  const ListarImportacoesRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    ListarImportacoesParameters p,
  ) => _traduzir(e, 'listar importações de contatos');
}

final class DesfazerImportacaoRepository
    extends
        RepositoryBase<
          ResultadoDesfazer,
          DesfazerImportacaoParameters,
          ContatosError
        > {
  const DesfazerImportacaoRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    DesfazerImportacaoParameters p,
  ) => _traduzir(e, 'desfazer importação de contatos');
}

final class ListarConexoesComAgendaRepository
    extends
        RepositoryBase<
          List<ConexaoComAgenda>,
          ListarConexoesComAgendaParameters,
          ContatosError
        > {
  const ListarConexoesComAgendaRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    ListarConexoesComAgendaParameters p,
  ) => _traduzir(e, 'listar conexões com agenda');
}

final class SincronizarAgendaRepository
    extends
        RepositoryBase<
          ResultadoSincronizacaoAgenda,
          SincronizarAgendaParameters,
          ContatosError
        > {
  const SincronizarAgendaRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    SincronizarAgendaParameters p,
  ) => _traduzir(e, 'sincronizar agenda');
}

final class ContarAgendaRepository
    extends
        RepositoryBase<ContagemAgenda, ConexaoAgendaParameters, ContatosError> {
  const ContarAgendaRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, ConexaoAgendaParameters p) =>
      _traduzir(e, 'contar agenda');
}

final class ResponderPerguntaAgendaRepository
    extends
        RepositoryBase<bool, ResponderPerguntaAgendaParameters, ContatosError> {
  const ResponderPerguntaAgendaRepository({required super.datasource});

  @override
  ContatosError mapError(
    Object e,
    StackTrace s,
    ResponderPerguntaAgendaParameters p,
  ) => _traduzir(e, 'responder pergunta da agenda');
}

final class PreverUniaoRepository
    extends
        RepositoryBase<PreviaDaUniao, PreverUniaoParameters, ContatosError> {
  const PreverUniaoRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, PreverUniaoParameters p) =>
      _traduzir(e, 'prever junção de contatos');
}

final class JuntarContatosRepository
    extends
        RepositoryBase<
          ResultadoDaUniao,
          JuntarContatosParameters,
          ContatosError
        > {
  const JuntarContatosRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, JuntarContatosParameters p) =>
      _traduzir(e, 'juntar contatos');
}

final class ListarUnioesRepository
    extends
        RepositoryBase<
          List<UniaoFeita>,
          ListarUnioesParameters,
          ContatosError
        > {
  const ListarUnioesRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, ListarUnioesParameters p) =>
      _traduzir(e, 'listar junções de contatos');
}

final class DesfazerUniaoRepository
    extends
        RepositoryBase<
          ResultadoDesfazerUniao,
          DesfazerUniaoParameters,
          ContatosError
        > {
  const DesfazerUniaoRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, DesfazerUniaoParameters p) =>
      _traduzir(e, 'desfazer junção de contatos');
}

final class ListarSugestoesRepository
    extends
        RepositoryBase<
          List<SugestaoDeUniao>,
          ListarSugestoesParameters,
          ContatosError
        > {
  const ListarSugestoesRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, ListarSugestoesParameters p) =>
      _traduzir(e, 'listar possíveis duplicados');
}

final class MarcarDistintosRepository
    extends RepositoryBase<Unit, MarcarDistintosParameters, ContatosError> {
  const MarcarDistintosRepository({required super.datasource});

  @override
  ContatosError mapError(Object e, StackTrace s, MarcarDistintosParameters p) =>
      _traduzir(e, 'marcar contatos como distintos');
}
