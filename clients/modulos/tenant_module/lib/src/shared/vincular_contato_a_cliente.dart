import 'package:dependencies_module/dependencies_module.dart';

import '../features/clientes/domain/usecases/clientes_usecases.dart';
import '../features/clientes/presentation/controllers/clientes_controllers.dart';
import '../features/clientes/presentation/widgets/seletor_de_cliente.dart';
import '../features/contatos/domain/parameters/contatos_parameters.dart';
import '../features/contatos/domain/services/cadastro_de_contato.dart';

/// Um controlador de clientes para janelas que abrem fora da tela Clientes.
/// Quem cria fecha.
ClientesController novoClientesController() => ClientesController(
  listar: inject<ListarClientesUsecase>(),
  salvar: inject<SalvarClienteUsecase>(),
  definirAtivo: inject<DefinirClienteAtivoUsecase>(),
  contatos: inject<ListarContatosDoClienteUsecase>(),
  vincular: inject<VincularContatoUsecase>(),
  consultarCnpj: inject<ConsultarCnpjUsecase>(),
);

/// F2 (plano 47) — abre o seletor e devolve o cliente escolhido ou criado.
/// `null` = desistiu.
Future<int?> escolherCliente(BuildContext context) async {
  final controller = novoClientesController();
  try {
    return await showDialog<int>(
      context: context,
      builder: (_) => SeletorDeCliente(controller: controller),
    );
  } finally {
    await controller.close();
  }
}

/// F2 — escolhe um cliente e o liga ao contato. `true` = ligou.
Future<bool> vincularContatoACliente(
  BuildContext context,
  int contatoId,
) async {
  final clienteId = await escolherCliente(context);
  if (clienteId == null || !context.mounted) return false;
  return _alterar(context, contatoId, clienteId, AcaoNaEmpresa.ligar);
}

/// F2 — a empresa passa a ser a que aparece no cartão. `true` = trocou.
Future<bool> tornarEmpresaPrincipal(
  BuildContext context,
  int contatoId,
  int clienteId,
) => _alterar(context, contatoId, clienteId, AcaoNaEmpresa.tornarPrincipal);

Future<bool> _alterar(
  BuildContext context,
  int contatoId,
  int clienteId,
  AcaoNaEmpresa acao,
) async {
  final res = await inject<CadastroDeContato>().alterarEmpresa(
    AlterarEmpresaParameters(
      contatoId: contatoId,
      clienteId: clienteId,
      acao: acao,
    ),
  );
  if (res case Failure(:final error)) {
    if (context.mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(error.message)));
    }
    return false;
  }
  return true;
}
