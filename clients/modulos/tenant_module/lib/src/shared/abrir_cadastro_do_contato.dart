import 'package:dependencies_module/dependencies_module.dart';

import '../features/contatos/domain/services/cadastro_de_contato.dart';
import '../features/contatos/presentation/widgets/dialogo_contato.dart';
import 'permissoes.dart';

/// F1 (plano 47) — o cadastro do contato aberto a partir da ficha do
/// atendimento: a mesma janela da tela de Contatos, com os mesmos campos.
///
/// Lê o contato do servidor antes de abrir. `true` = algo foi gravado.
Future<bool> abrirCadastroDoContatoPorId(
  BuildContext context,
  int contatoId,
) async {
  final cadastro = inject<CadastroDeContato>();
  final res = await cadastro.obter(contatoId);
  if (!context.mounted) return false;
  switch (res) {
    case Failure(:final error):
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(error.message)));
      return false;
    case Success(:final value):
      return abrirEdicaoDeContato(
        context,
        value,
        cadastro,
        somenteLeitura: !podeAlterarContatos(),
      );
  }
}

/// A sessão pode alterar o cadastro de contatos (`clientes:write`)?
bool podeAlterarContatos() => sessaoPodeAlterar('/tenant/contatos');
