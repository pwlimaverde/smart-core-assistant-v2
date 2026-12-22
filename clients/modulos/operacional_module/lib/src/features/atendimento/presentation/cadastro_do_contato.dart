import 'package:dependencies_module/dependencies_module.dart' show GetIt;
import 'package:flutter/widgets.dart' show BuildContext;

/// F1 (plano 47) — o cadastro completo do contato, aberto da ficha.
///
/// A janela é do `tenant_module`, que este módulo não conhece: vem pronta do
/// app hospedeiro, pelo mesmo motivo do menu e da busca de contatos.
final class CadastroDoContato {
  /// Abre o cadastro do contato. `true` = algo foi gravado.
  final Future<bool> Function(BuildContext context, int contatoId) abrir;

  /// A sessão pode alterar o cadastro (`clientes:write`)? Sem isso, a janela
  /// abre só para leitura.
  final bool Function() podeAlterar;

  /// F2 (plano 47) — escolhe (ou cria) um cliente e o liga ao contato. `true` =
  /// ligou.
  final Future<bool> Function(BuildContext context, int contatoId) vincular;

  /// F2 — a empresa passa a ser a que aparece no cartão. `true` = trocou.
  final Future<bool> Function(
    BuildContext context,
    int contatoId,
    int clienteId,
  )
  tornarPrincipal;

  const CadastroDoContato({
    required this.abrir,
    required this.podeAlterar,
    required this.vincular,
    required this.tornarPrincipal,
  });

  /// `null` sem registro (teste de tela, app sem cadastro).
  static CadastroDoContato? get registrado =>
      GetIt.instance.isRegistered<CadastroDoContato>()
      ? GetIt.instance<CadastroDoContato>()
      : null;
}
