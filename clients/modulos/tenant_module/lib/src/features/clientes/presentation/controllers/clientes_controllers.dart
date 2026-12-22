import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/clientes_errors.dart';
import '../../domain/model/cartao_cnpj.dart';
import '../../domain/model/cliente.dart';
import '../../domain/parameters/clientes_parameters.dart';
import '../../domain/usecases/clientes_usecases.dart';

// ignore_for_file: prefer_initializing_formals

/// B10 (N11 E5) — clientes do tenant.
final class ClientesController extends BaseController<List<Cliente>> {
  final ListarClientesUsecase _listar;
  final SalvarClienteUsecase _salvar;
  final DefinirClienteAtivoUsecase _definirAtivo;
  final ListarContatosDoClienteUsecase _contatos;
  final VincularContatoUsecase _vincular;
  final ConsultarCnpjUsecase? _consultarCnpj;

  String _busca = '';
  bool _incluirInativos = false;

  ClientesController({
    required ListarClientesUsecase listar,
    required SalvarClienteUsecase salvar,
    required DefinirClienteAtivoUsecase definirAtivo,
    required ListarContatosDoClienteUsecase contatos,
    required VincularContatoUsecase vincular,
    ConsultarCnpjUsecase? consultarCnpj,
  }) : _listar = listar,
       _salvar = salvar,
       _definirAtivo = definirAtivo,
       _contatos = contatos,
       _vincular = vincular,
       _consultarCnpj = consultarCnpj;

  /// C3 (plano 44) — a tela só mostra "Buscar" quando há quem consulte.
  bool get podeConsultarCnpj => _consultarCnpj != null;

  /// C3 — dados públicos da empresa pelo CNPJ. Não mexe no estado da lista:
  /// quem pergunta é o diálogo, e a falha não impede o cadastro manual.
  Future<ReturnSuccessOrError<ConsultaCnpj, ClientesError>> consultarCnpj(
    String cnpj, {
    bool atualizar = false,
  }) {
    final usecase = _consultarCnpj;
    if (usecase == null) {
      return Future.value(const Failure(ConsultaCnpjIndisponivel()));
    }
    return usecase(ConsultarCnpjParameters(cnpj: cnpj, atualizar: atualizar));
  }

  String get busca => _busca;
  bool get incluirInativos => _incluirInativos;

  Future<void> carregar({String? busca, bool? incluirInativos}) {
    if (busca != null) _busca = busca;
    if (incluirInativos != null) _incluirInativos = incluirInativos;
    return execute<ClientesError>(
      () => _listar(
        ListarClientesParameters(
          busca: _busca,
          incluirInativos: _incluirInativos,
        ),
      ),
    );
  }

  /// F2 (plano 47) — procura sem mexer no estado da lista (o seletor de cliente
  /// abre por cima de outras telas).
  Future<ReturnSuccessOrError<List<Cliente>, ClientesError>> procurar(
    String busca,
  ) => _listar(ListarClientesParameters(busca: busca));

  /// Devolve o erro, ou `null` no sucesso — a janela mostra o erro dentro dela.
  /// [aoGravar] recebe o id do cliente gravado.
  Future<ClientesError?> salvar({
    int? id,
    required DadosCliente dados,
    bool anexarCartaoCnpj = false,
    void Function(int id)? aoGravar,
  }) async {
    final res = await _salvar(
      SalvarClienteParameters(
        id: id,
        dados: dados,
        anexarCartaoCnpj: anexarCartaoCnpj,
      ),
    );
    switch (res) {
      case Failure(:final error):
        return error;
      case Success(:final value):
        aoGravar?.call(value);
    }
    await carregar();
    return null;
  }

  Future<ClientesError?> definirAtivo({
    required int id,
    required bool ativo,
  }) async {
    final res = await _definirAtivo(
      DefinirClienteAtivoParameters(id: id, ativo: ativo),
    );
    if (res case Failure(:final error)) return error;
    await carregar();
    return null;
  }

  Future<ReturnSuccessOrError<List<ContatoDoCliente>, ClientesError>>
  contatosDe(int clienteId) => _contatos(ClienteIdParameters(id: clienteId));

  /// Liga ou desliga; recarrega a lista para o contador acompanhar.
  Future<ClientesError?> vincular({
    required int clienteId,
    required int contatoId,
    bool vincular = true,
  }) async {
    final res = await _vincular(
      VincularContatoParameters(
        clienteId: clienteId,
        contatoId: contatoId,
        vincular: vincular,
      ),
    );
    if (res case Failure(:final error)) return error;
    await carregar();
    return null;
  }
}
