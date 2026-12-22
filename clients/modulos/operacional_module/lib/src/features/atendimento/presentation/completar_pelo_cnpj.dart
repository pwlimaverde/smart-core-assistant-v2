import 'package:dependencies_module/dependencies_module.dart' show GetIt;
import 'package:flutter/widgets.dart' show BuildContext;

import '../domain/model/contato_da_conversa.dart';

/// C4 (plano 44) — abre o cadastro do cliente já com a busca do CNPJ feita.
/// `true` quando o cadastro foi salvo.
typedef AbrirCadastroPeloCnpj =
    Future<bool> Function(BuildContext context, ClienteDaConversa cliente);

/// "Completar pelo CNPJ" da ficha.
///
/// O formulário com a busca, o cartão e a pergunta das divergências é do
/// `tenant_module`, que este módulo não conhece: a função vem pronta do app
/// hospedeiro, pelo mesmo motivo do menu e da busca de contatos.
final class CompletarPeloCnpj {
  final AbrirCadastroPeloCnpj abrir;

  const CompletarPeloCnpj(this.abrir);

  /// `null` sem registro (testes de tela, app que não sabe consultar CNPJ): a
  /// ficha não oferece o botão.
  static CompletarPeloCnpj? get registrado =>
      GetIt.instance.isRegistered<CompletarPeloCnpj>()
      ? GetIt.instance<CompletarPeloCnpj>()
      : null;
}
