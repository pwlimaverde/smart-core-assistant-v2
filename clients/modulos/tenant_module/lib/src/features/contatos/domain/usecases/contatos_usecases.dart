import 'dart:developer' as developer;

import 'package:return_success_or_error/return_success_or_error.dart';

import '../errors/contatos_errors.dart';
import '../model/contato.dart';
import '../model/resultado_ia_em_lote.dart';
import '../model/agenda.dart';
import '../model/importacao.dart';
import '../model/resultado_lista_branca.dart';
import '../model/uniao.dart';
import '../parameters/contatos_parameters.dart';

ContatosError _inesperado(String operacao, Object e, StackTrace s) {
  developer.log(
    '$operacao: exceção fora da fronteira',
    name: 'tenant_module.contatos.usecase',
    error: e,
    stackTrace: s,
  );
  return const ContatosInesperado();
}

final class ListarContatosUsecase
    extends
        UsecaseBaseCallData<
          PaginaDeContatos,
          PaginaDeContatos,
          ListarContatosParameters,
          ContatosError
        > {
  const ListarContatosUsecase({required super.repository});

  @override
  ProcessData<
    PaginaDeContatos,
    PaginaDeContatos,
    ListarContatosParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('listar contatos', e, s);
}

final class CriarContatoUsecase
    extends
        UsecaseBaseCallData<
          Contato,
          Contato,
          CriarContatoParameters,
          ContatosError
        > {
  const CriarContatoUsecase({required super.repository});

  @override
  ProcessData<Contato, Contato, CriarContatoParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('criar contato', e, s);
}

final class AtualizarContatoUsecase
    extends
        UsecaseBaseCallData<
          Unit,
          Unit,
          AtualizarContatoParameters,
          ContatosError
        > {
  const AtualizarContatoUsecase({required super.repository});

  @override
  ProcessData<Unit, Unit, AtualizarContatoParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('atualizar contato', e, s);
}

final class SalvarEmailUsecase
    extends
        UsecaseBaseCallData<
          List<EmailDeContato>,
          List<EmailDeContato>,
          SalvarEmailParameters,
          ContatosError
        > {
  const SalvarEmailUsecase({required super.repository});

  @override
  ProcessData<
    List<EmailDeContato>,
    List<EmailDeContato>,
    SalvarEmailParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('salvar e-mail do contato', e, s);
}

final class RemoverEmailUsecase
    extends
        UsecaseBaseCallData<
          List<EmailDeContato>,
          List<EmailDeContato>,
          RemoverEmailParameters,
          ContatosError
        > {
  const RemoverEmailUsecase({required super.repository});

  @override
  ProcessData<
    List<EmailDeContato>,
    List<EmailDeContato>,
    RemoverEmailParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('remover e-mail do contato', e, s);
}

/// F4 (plano 47) — acrescenta, altera ou remove um número.
final class AlterarNumeroUsecase
    extends
        UsecaseBaseCallData<
          List<NumeroDeContato>,
          List<NumeroDeContato>,
          AlterarNumeroParameters,
          ContatosError
        > {
  const AlterarNumeroUsecase({required super.repository});

  @override
  ProcessData<
    List<NumeroDeContato>,
    List<NumeroDeContato>,
    AlterarNumeroParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('alterar número do contato', e, s);
}

final class AlterarEmpresaUsecase
    extends
        UsecaseBaseCallData<
          List<EmpresaDeContato>,
          List<EmpresaDeContato>,
          AlterarEmpresaParameters,
          ContatosError
        > {
  const AlterarEmpresaUsecase({required super.repository});

  @override
  ProcessData<
    List<EmpresaDeContato>,
    List<EmpresaDeContato>,
    AlterarEmpresaParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('alterar empresa do contato', e, s);
}

final class DefinirContatoAtivoUsecase
    extends
        UsecaseBaseCallData<
          Unit,
          Unit,
          DefinirContatoAtivoParameters,
          ContatosError
        > {
  const DefinirContatoAtivoUsecase({required super.repository});

  @override
  ProcessData<Unit, Unit, DefinirContatoAtivoParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('definir contato ativo', e, s);
}

/// F3 — liga ou desliga a IA de um contato.
final class DefinirIaDoContatoUsecase
    extends
        UsecaseBaseCallData<
          Unit,
          Unit,
          DefinirIaDoContatoParameters,
          ContatosError
        > {
  const DefinirIaDoContatoUsecase({required super.repository});

  @override
  ProcessData<Unit, Unit, DefinirIaDoContatoParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('definir IA do contato', e, s);
}

/// F6 — simulação ou confirmação do "Ativar/Desativar IA de todos".
final class DefinirIaEmLoteUsecase
    extends
        UsecaseBaseCallData<
          ResultadoIaEmLote,
          ResultadoIaEmLote,
          IaEmLoteParametros,
          ContatosError
        > {
  const DefinirIaEmLoteUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoIaEmLote,
    ResultadoIaEmLote,
    IaEmLoteParametros,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('IA em lote', e, s);
}

/// A2 (plano 44) — simulação ou confirmação da lista branca de um contato.
final class DefinirListaBrancaUsecase
    extends
        UsecaseBaseCallData<
          ResultadoListaBranca,
          ResultadoListaBranca,
          DefinirListaBrancaParameters,
          ContatosError
        > {
  const DefinirListaBrancaUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoListaBranca,
    ResultadoListaBranca,
    DefinirListaBrancaParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('lista branca do contato', e, s);
}

/// D2 (plano 44) — importar arquivo de contatos.
final class ImportarArquivoUsecase
    extends
        UsecaseBaseCallData<
          ResultadoImportacaoArquivo,
          ResultadoImportacaoArquivo,
          ImportarArquivoParameters,
          ContatosError
        > {
  const ImportarArquivoUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoImportacaoArquivo,
    ResultadoImportacaoArquivo,
    ImportarArquivoParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('importar arquivo de contatos', e, s);
}

/// D2 (plano 44) — listar importações de contatos.
final class ListarImportacoesUsecase
    extends
        UsecaseBaseCallData<
          List<LoteDeImportacao>,
          List<LoteDeImportacao>,
          ListarImportacoesParameters,
          ContatosError
        > {
  const ListarImportacoesUsecase({required super.repository});

  @override
  ProcessData<
    List<LoteDeImportacao>,
    List<LoteDeImportacao>,
    ListarImportacoesParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('listar importações de contatos', e, s);
}

/// D2 (plano 44) — desfazer importação de contatos.
final class DesfazerImportacaoUsecase
    extends
        UsecaseBaseCallData<
          ResultadoDesfazer,
          ResultadoDesfazer,
          DesfazerImportacaoParameters,
          ContatosError
        > {
  const DesfazerImportacaoUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoDesfazer,
    ResultadoDesfazer,
    DesfazerImportacaoParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('desfazer importação de contatos', e, s);
}

/// B3 (plano 44) — listar conexões com agenda.
final class ListarConexoesComAgendaUsecase
    extends
        UsecaseBaseCallData<
          List<ConexaoComAgenda>,
          List<ConexaoComAgenda>,
          ListarConexoesComAgendaParameters,
          ContatosError
        > {
  const ListarConexoesComAgendaUsecase({required super.repository});

  @override
  ProcessData<
    List<ConexaoComAgenda>,
    List<ConexaoComAgenda>,
    ListarConexoesComAgendaParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('listar conexões com agenda', e, s);
}

/// B3 (plano 44) — sincronizar agenda.
final class SincronizarAgendaUsecase
    extends
        UsecaseBaseCallData<
          ResultadoSincronizacaoAgenda,
          ResultadoSincronizacaoAgenda,
          SincronizarAgendaParameters,
          ContatosError
        > {
  const SincronizarAgendaUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoSincronizacaoAgenda,
    ResultadoSincronizacaoAgenda,
    SincronizarAgendaParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('sincronizar agenda', e, s);
}

/// B3 (plano 44) — contar agenda.
final class ContarAgendaUsecase
    extends
        UsecaseBaseCallData<
          ContagemAgenda,
          ContagemAgenda,
          ConexaoAgendaParameters,
          ContatosError
        > {
  const ContarAgendaUsecase({required super.repository});

  @override
  ProcessData<
    ContagemAgenda,
    ContagemAgenda,
    ConexaoAgendaParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('contar agenda', e, s);
}

/// B3 (plano 44) — responder pergunta da agenda.
final class ResponderPerguntaAgendaUsecase
    extends
        UsecaseBaseCallData<
          bool,
          bool,
          ResponderPerguntaAgendaParameters,
          ContatosError
        > {
  const ResponderPerguntaAgendaUsecase({required super.repository});

  @override
  ProcessData<bool, bool, ResponderPerguntaAgendaParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('responder pergunta da agenda', e, s);
}

/// F5 (plano 47) — prévia da junção.
final class PreverUniaoUsecase
    extends
        UsecaseBaseCallData<
          PreviaDaUniao,
          PreviaDaUniao,
          PreverUniaoParameters,
          ContatosError
        > {
  const PreverUniaoUsecase({required super.repository});

  @override
  ProcessData<
    PreviaDaUniao,
    PreviaDaUniao,
    PreverUniaoParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('prever junção de contatos', e, s);
}

/// F5 (plano 47) — juntar dois contatos.
final class JuntarContatosUsecase
    extends
        UsecaseBaseCallData<
          ResultadoDaUniao,
          ResultadoDaUniao,
          JuntarContatosParameters,
          ContatosError
        > {
  const JuntarContatosUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoDaUniao,
    ResultadoDaUniao,
    JuntarContatosParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('juntar contatos', e, s);
}

/// F5 (plano 47) — as junções recentes.
final class ListarUnioesUsecase
    extends
        UsecaseBaseCallData<
          List<UniaoFeita>,
          List<UniaoFeita>,
          ListarUnioesParameters,
          ContatosError
        > {
  const ListarUnioesUsecase({required super.repository});

  @override
  ProcessData<
    List<UniaoFeita>,
    List<UniaoFeita>,
    ListarUnioesParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('listar junções de contatos', e, s);
}

/// F5 (plano 47) — desfazer uma junção.
final class DesfazerUniaoUsecase
    extends
        UsecaseBaseCallData<
          ResultadoDesfazerUniao,
          ResultadoDesfazerUniao,
          DesfazerUniaoParameters,
          ContatosError
        > {
  const DesfazerUniaoUsecase({required super.repository});

  @override
  ProcessData<
    ResultadoDesfazerUniao,
    ResultadoDesfazerUniao,
    DesfazerUniaoParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('desfazer junção de contatos', e, s);
}

/// F5c (plano 47) — os possíveis duplicados.
final class ListarSugestoesUsecase
    extends
        UsecaseBaseCallData<
          List<SugestaoDeUniao>,
          List<SugestaoDeUniao>,
          ListarSugestoesParameters,
          ContatosError
        > {
  const ListarSugestoesUsecase({required super.repository});

  @override
  ProcessData<
    List<SugestaoDeUniao>,
    List<SugestaoDeUniao>,
    ListarSugestoesParameters,
    ContatosError
  >
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('listar possíveis duplicados', e, s);
}

/// F5c (plano 47) — a dupla não volta como sugestão.
final class MarcarDistintosUsecase
    extends
        UsecaseBaseCallData<
          Unit,
          Unit,
          MarcarDistintosParameters,
          ContatosError
        > {
  const MarcarDistintosUsecase({required super.repository});

  @override
  ProcessData<Unit, Unit, MarcarDistintosParameters, ContatosError>
  get process =>
      (data, _) => Success(data);

  @override
  ContatosError onUnexpected(Object e, StackTrace s) =>
      _inesperado('marcar contatos como distintos', e, s);
}
