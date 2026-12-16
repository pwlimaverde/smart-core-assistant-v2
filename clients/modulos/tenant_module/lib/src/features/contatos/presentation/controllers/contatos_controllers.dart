import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/contatos_errors.dart';
import '../../domain/model/contato.dart';
import '../../domain/model/resultado_ia_em_lote.dart';
import '../../domain/model/importacao.dart';
import '../../domain/model/resultado_lista_branca.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../../domain/usecases/contatos_usecases.dart';

// ignore_for_file: prefer_initializing_formals

/// Contatos do tenant.
final class ContatosController extends BaseController<List<Contato>> {
  final ListarContatosUsecase _listar;
  final CriarContatoUsecase _criar;
  final AtualizarContatoUsecase _atualizar;
  final DefinirContatoAtivoUsecase _definirAtivo;
  final DefinirIaDoContatoUsecase _definirIa;
  final DefinirIaEmLoteUsecase _iaEmLote;
  final DefinirListaBrancaUsecase _definirListaBranca;
  final ImportarArquivoUsecase _importarArquivo;
  final ListarImportacoesUsecase _listarImportacoes;
  final DesfazerImportacaoUsecase _desfazerImportacao;

  /// O que está filtrando a lista agora. Guardado aqui para que recarregar
  /// (botão ou volta de outra tela) não perca o filtro que a pessoa digitou.
  String _busca = '';

  ContatosController({
    required ListarContatosUsecase listar,
    required CriarContatoUsecase criar,
    required AtualizarContatoUsecase atualizar,
    required DefinirContatoAtivoUsecase definirAtivo,
    required DefinirIaDoContatoUsecase definirIa,
    required DefinirIaEmLoteUsecase iaEmLote,
    required DefinirListaBrancaUsecase definirListaBranca,
    required ImportarArquivoUsecase importarArquivo,
    required ListarImportacoesUsecase listarImportacoes,
    required DesfazerImportacaoUsecase desfazerImportacao,
  }) : _listar = listar,
       _criar = criar,
       _atualizar = atualizar,
       _definirAtivo = definirAtivo,
       _definirIa = definirIa,
       _iaEmLote = iaEmLote,
       _definirListaBranca = definirListaBranca,
       _importarArquivo = importarArquivo,
       _listarImportacoes = listarImportacoes,
       _desfazerImportacao = desfazerImportacao;

  String get busca => _busca;

  /// F1 — quando a última recarga pedida por foto aconteceu.
  DateTime? _ultimaRecargaPorFoto;

  /// F1 — intervalo mínimo entre recargas pedidas por foto. A URL assinada vale
  /// 1 h: se a foto não abre logo depois de uma recarga, o problema é outro
  /// (storage fora do ar) e recarregar de novo não ajuda.
  static const intervaloRecargaPorFoto = Duration(minutes: 5);

  /// F1 — a URL assinada da foto venceu (vale 1 h) ou não abriu.
  ///
  /// Recarrega a lista com a mesma busca, o que assina URLs novas. Vários
  /// avatares falham juntos quando a tela fica aberta mais de uma hora: o
  /// primeiro aviso recarrega e os seguintes, dentro do intervalo, são
  /// ignorados. A recarga desmonta e remonta os avatares, então a trava fica
  /// aqui, e não no avatar — sem ela, uma foto que nunca abre viraria laço.
  void recarregarPorFotoQueFalhou() {
    final agora = DateTime.now();
    final ultima = _ultimaRecargaPorFoto;
    if (ultima != null && agora.difference(ultima) < intervaloRecargaPorFoto) {
      return;
    }
    _ultimaRecargaPorFoto = agora;
    carregar();
  }

  /// A busca é do servidor, não da lista já carregada: existe teto de linhas,
  /// e filtrar no cliente esconderia quem ficou além dele.
  Future<void> carregar({String? busca}) {
    if (busca != null) _busca = busca;
    return execute<ContatosError>(
      () => _listar(ListarContatosParameters(busca: _busca)),
    );
  }

  /// Devolve o erro, ou `null` em caso de sucesso.
  ///
  /// A janela precisa do erro para mostrá-lo **dentro dela** — fechar e piscar
  /// um aviso atrás faria a pessoa perder o que digitou.
  Future<ContatosError?> criar(CriarContatoParameters p) async {
    final res = await _criar(p);
    if (res case Failure(:final error)) return error;
    await carregar();
    return null;
  }

  Future<ContatosError?> atualizar(AtualizarContatoParameters p) async {
    final res = await _atualizar(p);
    if (res case Failure(:final error)) return error;
    await carregar();
    return null;
  }

  Future<ContatosError?> definirAtivo({
    required int id,
    required bool ativo,
  }) async {
    final res = await _definirAtivo(
      DefinirContatoAtivoParameters(id: id, ativo: ativo),
    );
    if (res case Failure(:final error)) return error;
    await carregar();
    return null;
  }

  /// F3 — liga ou desliga a IA de um contato, com atualização otimista.
  ///
  /// A linha muda na hora (o interruptor responde ao toque); se o servidor
  /// recusar, ela volta ao estado anterior e o erro é devolvido para a tela
  /// avisar. Não recarrega a lista: ela continua onde a pessoa estava.
  Future<ContatosError?> definirIa({
    required int id,
    required bool habilitado,
  }) async {
    _trocarIa(id, habilitado);
    final res = await _definirIa(
      DefinirIaDoContatoParameters(id: id, habilitado: habilitado),
    );
    if (res case Failure(:final error)) {
      _trocarIa(id, !habilitado);
      return error;
    }
    return null;
  }

  void _trocarIa(int id, bool iaAtiva) {
    if (state case SuccessState(:final data)) {
      emit(
        SuccessState([for (final c in data) c.id == id ? c.comIa(iaAtiva) : c]),
      );
    }
  }

  /// A2 (plano 44) — primeiro passo da lista branca: o estado atual e
  /// quantos atendimentos abertos o contato tem (texto do diálogo).
  Future<ReturnSuccessOrError<ResultadoListaBranca, ContatosError>>
  simularListaBranca({required int id, required bool naLista}) =>
      _definirListaBranca(
        DefinirListaBrancaParameters(
          contatoId: id,
          naLista: naLista,
          simulacao: true,
        ),
      );

  /// A2 — põe o contato na lista branca ou o tira dela, com atualização
  /// otimista: a linha muda na hora e volta ao estado anterior se o servidor
  /// recusar (o erro é devolvido para a tela avisar).
  Future<ContatosError?> definirListaBranca({
    required int id,
    required bool naLista,
  }) async {
    _trocarListaBranca(id, naLista);
    final res = await _definirListaBranca(
      DefinirListaBrancaParameters(contatoId: id, naLista: naLista),
    );
    if (res case Failure(:final error)) {
      _trocarListaBranca(id, !naLista);
      return error;
    }
    // O servidor é quem decide: se o estado final for outro, a linha segue.
    if (res case Success(:final value) when value.naLista != naLista) {
      _trocarListaBranca(id, value.naLista);
    }
    return null;
  }

  void _trocarListaBranca(int id, bool naLista) {
    if (state case SuccessState(:final data)) {
      emit(
        SuccessState([
          for (final c in data) c.id == id ? c.comListaBranca(naLista) : c,
        ]),
      );
    }
  }

  /// D2 (plano 44) — prévia ou confirmação de um arquivo de contatos. Quando
  /// a confirmação grava, a lista é recarregada com a mesma busca.
  Future<ReturnSuccessOrError<ResultadoImportacaoArquivo, ContatosError>>
  importarArquivo(ImportarArquivoParameters p) async {
    final res = await _importarArquivo(p);
    if (res case Success(:final value) when value.aplicado) {
      await carregar();
    }
    return res;
  }

  /// D2 — os lotes de importação (arquivo e agenda).
  Future<ReturnSuccessOrError<List<LoteDeImportacao>, ContatosError>>
  listarImportacoes() => _listarImportacoes(const ListarImportacoesParameters());

  /// D2 — desfaz um lote e recarrega a lista.
  Future<ReturnSuccessOrError<ResultadoDesfazer, ContatosError>>
  desfazerImportacao(int importacaoId) async {
    final res = await _desfazerImportacao(
      DesfazerImportacaoParameters(importacaoId: importacaoId),
    );
    if (res case Success()) await carregar();
    return res;
  }

  /// F6 — primeiro passo: quantos contatos da busca atual mudariam.
  Future<ReturnSuccessOrError<ResultadoIaEmLote, ContatosError>>
  simularIaEmLote({required bool habilitado}) => _iaEmLote(
    IaEmLoteParametros(habilitado: habilitado, busca: _busca, simulacao: true),
  );

  /// F6 — confirmação com o número que a pessoa viu. Quando o servidor
  /// aplica, a lista é recarregada com a mesma busca; quando a contagem mudou
  /// (`aplicado = false`), nada mudou e o diálogo mostra o número novo.
  Future<ReturnSuccessOrError<ResultadoIaEmLote, ContatosError>>
  aplicarIaEmLote({required bool habilitado, required int esperado}) async {
    final res = await _iaEmLote(
      IaEmLoteParametros(
        habilitado: habilitado,
        busca: _busca,
        simulacao: false,
        esperado: esperado,
      ),
    );
    if (res case Success(:final value) when value.aplicado) {
      await carregar();
    }
    return res;
  }
}
