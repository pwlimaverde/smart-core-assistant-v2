import 'dart:typed_data';

import 'package:return_success_or_error/return_success_or_error.dart';

import '../model/importacao.dart';

final class ListarContatosParameters extends Parameters {
  /// Vazio = sem filtro. O servidor casa contra nome, nome de perfil do
  /// WhatsApp, empresa, e-mail e telefone.
  final String busca;

  /// O `proximoCursor` da página anterior. Vazio = a primeira.
  final String cursor;

  /// Só este contato (a edição lê antes de abrir). 0 = a lista.
  final int contatoId;

  const ListarContatosParameters({
    this.busca = '',
    this.cursor = '',
    this.contatoId = 0,
  });
}

/// O que a tela manda ao cadastrar um cliente (C4).
///
/// O telefone vai como a pessoa digitou. Quem normaliza é o servidor, e é ele
/// que devolve o número final — se o cliente fizesse isso por conta, dois
/// lugares decidiriam o mesmo formato e um deles acabaria diferente do que a
/// ingestão grava.
final class CriarContatoParameters extends Parameters {
  final String telefone;
  final String nomeContato;
  final String email;
  final String cargo;
  final String setor;
  final String segmento;
  final String observacoes;

  const CriarContatoParameters({
    required this.telefone,
    this.nomeContato = '',
    this.email = '',
    this.cargo = '',
    this.setor = '',
    this.segmento = '',
    this.observacoes = '',
  });
}

/// O que a tela edita. `null` = não mexe; texto vazio = apaga.
///
/// Os e-mails têm chamadas próprias ([SalvarEmailParameters]).
///
/// [telefone] vazio é "não mexe": o servidor só aceita a troca enquanto o
/// contato não tem conversa, e mandar o número atual de volta em toda edição
/// faria a recusa aparecer sem ninguém ter pedido nada.
final class AtualizarContatoParameters extends Parameters {
  final int id;
  final String? nomeContato;
  final String? cargo;
  final String? setor;
  final String? segmento;
  final String? observacoes;
  final String telefone;

  const AtualizarContatoParameters({
    required this.id,
    this.nomeContato,
    this.cargo,
    this.setor,
    this.segmento,
    this.observacoes,
    this.telefone = '',
  });

  /// Nada mudou: não há o que mandar ao servidor.
  bool get vazio =>
      nomeContato == null &&
      cargo == null &&
      setor == null &&
      segmento == null &&
      observacoes == null &&
      telefone.isEmpty;
}

/// F1 (plano 47) — acrescenta ([emailId] 0) ou altera um e-mail do contato.
/// Campo `null` = não mexe.
final class SalvarEmailParameters extends Parameters {
  final int contatoId;
  final int emailId;
  final String? email;
  final String? rotulo;

  /// `true` = passa a ser o principal.
  final bool principal;

  const SalvarEmailParameters({
    required this.contatoId,
    this.emailId = 0,
    this.email,
    this.rotulo,
    this.principal = false,
  });
}

/// F4 (plano 47) — o que fazer com um número do contato.
enum AcaoNoNumero { adicionar, alterar, remover }

final class AlterarNumeroParameters extends Parameters {
  final int contatoId;
  final AcaoNoNumero acao;

  /// 0 ao adicionar.
  final int numeroId;

  /// Só ao adicionar, como a pessoa digitou: o servidor normaliza.
  final String telefone;

  /// `null` = não mexe.
  final String? rotulo;

  /// `true` = passa a ser o principal.
  final bool principal;

  const AlterarNumeroParameters({
    required this.contatoId,
    required this.acao,
    this.numeroId = 0,
    this.telefone = '',
    this.rotulo,
    this.principal = false,
  });
}

final class RemoverEmailParameters extends Parameters {
  final int contatoId;
  final int emailId;

  const RemoverEmailParameters({
    required this.contatoId,
    required this.emailId,
  });
}

/// F2 (plano 47) — o que fazer com a empresa ligada ao contato.
enum AcaoNaEmpresa { ligar, desligar, tornarPrincipal }

final class AlterarEmpresaParameters extends Parameters {
  final int contatoId;
  final int clienteId;
  final AcaoNaEmpresa acao;

  const AlterarEmpresaParameters({
    required this.contatoId,
    required this.clienteId,
    required this.acao,
  });
}

final class DefinirContatoAtivoParameters extends Parameters {
  final int id;
  final bool ativo;

  const DefinirContatoAtivoParameters({required this.id, required this.ativo});
}

/// F3 — o interruptor da IA de um contato.
final class DefinirIaDoContatoParameters extends Parameters {
  final int id;
  final bool habilitado;

  const DefinirIaDoContatoParameters({
    required this.id,
    required this.habilitado,
  });
}

/// F6 — "Ativar/Desativar IA de todos".
///
/// O conjunto é o da [busca] (vazia = todos do tenant), resolvido pelo
/// servidor: o app nunca manda lista de ids. [simulacao] só conta; a
/// confirmação leva o [esperado] que a pessoa viu.
final class IaEmLoteParametros extends Parameters {
  final bool habilitado;
  final String busca;
  final bool simulacao;
  final int esperado;

  const IaEmLoteParametros({
    required this.habilitado,
    required this.busca,
    required this.simulacao,
    this.esperado = 0,
  });
}

/// A2 (plano 44) — pôr o contato na lista branca ou tirá-lo dela.
///
/// [simulacao] só devolve o estado atual e os atendimentos abertos (texto do
/// diálogo); a confirmação altera.
final class DefinirListaBrancaParameters extends Parameters {
  final int contatoId;
  final bool naLista;
  final bool simulacao;

  const DefinirListaBrancaParameters({
    required this.contatoId,
    required this.naLista,
    this.simulacao = false,
  });
}

/// D2 (plano 44) — prévia ou confirmação de um arquivo de contatos.
///
/// O conteúdo vai já sem as fotos do vCard. A confirmação reenvia o mesmo
/// arquivo com o [esperado] e o [conteudoSha256] que a prévia devolveu.
final class ImportarArquivoParameters extends Parameters {
  final String nomeArquivo;
  final Uint8List conteudo;
  final bool simulacao;
  final int esperado;
  final String conteudoSha256;
  final bool iaAtiva;
  final bool naoRenomearDeClientes;
  final MapeamentoColunas? mapeamento;

  const ImportarArquivoParameters({
    required this.nomeArquivo,
    required this.conteudo,
    required this.simulacao,
    this.esperado = 0,
    this.conteudoSha256 = '',
    this.iaAtiva = false,
    this.naoRenomearDeClientes = false,
    this.mapeamento,
  });
}

/// D2 — a lista de lotes de importação.
final class ListarImportacoesParameters extends Parameters {
  const ListarImportacoesParameters();
}

/// D2 — desfazer um lote.
final class DesfazerImportacaoParameters extends Parameters {
  final int importacaoId;

  const DesfazerImportacaoParameters({required this.importacaoId});
}

/// B3 (plano 44) — as conexões com o estado da agenda.
final class ListarConexoesComAgendaParameters extends Parameters {
  const ListarConexoesComAgendaParameters();
}

/// B3 — prévia ou confirmação da sincronização da agenda de uma conexão.
final class SincronizarAgendaParameters extends Parameters {
  final int instanceId;
  final bool simulacao;
  final int esperado;
  final bool iaAtiva;
  final bool naoRenomearDeClientes;

  /// `pareamento` | `botao`.
  final String gatilho;

  const SincronizarAgendaParameters({
    required this.instanceId,
    required this.simulacao,
    required this.gatilho,
    this.esperado = 0,
    this.iaAtiva = false,
    this.naoRenomearDeClientes = false,
  });
}

/// B3 — uma conexão (contagem da agenda).
final class ConexaoAgendaParameters extends Parameters {
  final int instanceId;

  const ConexaoAgendaParameters({required this.instanceId});
}

/// B3 — a resposta da pergunta do pareamento.
final class ResponderPerguntaAgendaParameters extends Parameters {
  final int instanceId;
  final bool sincronizar;

  const ResponderPerguntaAgendaParameters({
    required this.instanceId,
    required this.sincronizar,
  });
}

/// F5 (plano 47) — prévia da junção de dois contatos.
final class PreverUniaoParameters extends Parameters {
  /// O que fica.
  final int principalId;

  /// O que sai.
  final int unidoId;

  const PreverUniaoParameters({
    required this.principalId,
    required this.unidoId,
  });
}

/// F5 — confirma a junção que a pessoa viu na prévia.
final class JuntarContatosParameters extends Parameters {
  final int principalId;
  final int unidoId;

  /// Os conflitos em que vale o valor do contato que sai.
  final List<String> camposDoUnido;
  final String resumo;

  const JuntarContatosParameters({
    required this.principalId,
    required this.unidoId,
    required this.resumo,
    this.camposDoUnido = const [],
  });
}

/// F5 — as junções recentes.
final class ListarUnioesParameters extends Parameters {
  const ListarUnioesParameters();
}

/// F5 — desfaz uma junção.
final class DesfazerUniaoParameters extends Parameters {
  final int uniaoId;

  const DesfazerUniaoParameters({required this.uniaoId});
}

/// F5c (plano 47) — os possíveis duplicados.
final class ListarSugestoesParameters extends Parameters {
  const ListarSugestoesParameters();
}

/// F5c — "Não são a mesma pessoa".
final class MarcarDistintosParameters extends Parameters {
  final int contatoA;
  final int contatoB;

  const MarcarDistintosParameters({
    required this.contatoA,
    required this.contatoB,
  });
}
