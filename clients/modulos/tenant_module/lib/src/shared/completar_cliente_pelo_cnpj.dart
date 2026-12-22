import 'package:dependencies_module/dependencies_module.dart';
import 'package:operacional_module/operacional_module.dart';

import '../features/clientes/domain/model/cliente.dart';
import '../features/clientes/domain/usecases/clientes_usecases.dart';
import '../features/clientes/presentation/controllers/clientes_controllers.dart';
import '../features/clientes/presentation/widgets/dialogo_cliente.dart';

/// C4 (plano 44) — "Completar pelo CNPJ" da ficha do atendimento.
///
/// Reaproveita o formulário da tela Clientes (busca, cartão CNPJ, divergências
/// campo a campo): nada é gravado sem o atendente salvar. Mora aqui pelo mesmo
/// motivo de `buscarContatosDoTenant`: cadastro de cliente é deste módulo.
Future<bool> completarClientePeloCnpj(
  BuildContext context,
  ClienteDaConversa c,
) async {
  final controller = ClientesController(
    listar: inject<ListarClientesUsecase>(),
    salvar: inject<SalvarClienteUsecase>(),
    definirAtivo: inject<DefinirClienteAtivoUsecase>(),
    contatos: inject<ListarContatosDoClienteUsecase>(),
    vincular: inject<VincularContatoUsecase>(),
    consultarCnpj: inject<ConsultarCnpjUsecase>(),
  );
  try {
    return await abrirEdicaoComBuscaDeCnpj(
      context,
      Cliente(
        id: c.id,
        ativo: true,
        contatos: 0,
        dados: DadosCliente(
          nomeFantasia: c.nomeFantasia,
          razaoSocial: c.razaoSocial,
          tipo: 'pj',
          cnpj: c.cnpj,
          telefone: c.telefone,
          email: c.email,
          site: c.site,
          ramoAtividade: c.segmento,
          cargoResponsavel: c.cargoResponsavel,
          observacoes: c.observacoes,
          cep: c.cep,
          logradouro: c.logradouro,
          numero: c.numero,
          complemento: c.complemento,
          bairro: c.bairro,
          cidade: c.cidade,
          uf: c.uf,
        ),
      ),
      controller,
    );
  } finally {
    await controller.close();
  }
}
